#!/usr/bin/env bash
# Construit et publie les paquets Linux x86_64 sans GitHub Actions.
#
#   scripts/release.sh build   vérifie le code et remplit target/dist/
#   scripts/release.sh draft   build, puis release GitHub en brouillon
set -euo pipefail

readonly APP_ID=app.klap.Klap
readonly RUNTIME=26.08
readonly IMAGE=localhost/klap-build

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)
cd "$root"
dist=$root/target/dist

die() { echo "Erreur : $*" >&2; exit 1; }
step() { printf '\n==> %s\n' "$*"; }

# Podman et flatpak sont ceux de l'hôte, même depuis une toolbox.
host=()
if [[ -e /run/.containerenv ]]; then
  command -v distrobox-host-exec >/dev/null || die "distrobox-host-exec est introuvable"
  host=(distrobox-host-exec)
fi
on_host() { "${host[@]}" "$@"; }
# Chemin du dépôt vu par l'hôte.
hroot=${root#/run/host}

version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)
[[ -n $version ]] || die "version absente de Cargo.toml"
tag=v$version

in_container() {
  on_host podman run --rm --security-opt label=disable \
    -v "$hroot:/src" \
    -v klap-build-target:/src/target \
    -v klap-build-registry:/opt/cargo/registry \
    -v "$hroot/target/dist:/dist" \
    "$IMAGE" bash -euo pipefail -c "$1"
}

build() {
  [[ $(uname -m) == x86_64 ]] || die "seul x86_64 est pris en charge"
  rm -rf "$dist"
  mkdir -p "$dist"

  step "Image de construction"
  on_host podman build -t "$IMAGE" -f "$hroot/packaging/Containerfile" "$hroot/packaging"

  step "Vérifications"
  in_container '
    cargo fmt --all --check
    appstreamcli validate --no-net packaging/flatpak/*.metainfo.xml
    cargo clippy --workspace --all-targets --locked -- -D warnings
    cargo test --workspace --locked
    KLAP_SCREENSHOTS=/tmp/screens cargo test -p klap-app --test screens --locked'

  step "AppImage, deb et rpm"
  in_container '
    rm -rf target/packages target/generate-rpm
    cargo build --release --locked -p klap-app -p klap-cli
    cargo packager --release --packages klap --formats deb,appimage --out-dir /src/target/packages
    cargo generate-rpm -p crates/klap-app --auto-req disabled
    cp target/packages/*.deb target/packages/*.AppImage target/generate-rpm/*.rpm /dist/
    install -m755 target/release/klap target/release/klap-cli /dist/'

  step "Flatpak"
  flatpak_bundle
  rm "$dist/klap" "$dist/klap-cli"

  (cd "$dist" && sha256sum -- * >SHA256SUMS.tmp && mv SHA256SUMS.tmp SHA256SUMS)
  step "Paquets dans $dist"
  ls -lh "$dist"
}

# Le binaire du conteneur suffit : le runtime a une glibc plus récente et toutes
# les bibliothèques nécessaires. flatpak-builder n'apporterait rien.
flatpak_bundle() {
  local work=$root/target/flatpak app size
  app=$work/app
  rm -rf "$work"
  mkdir -p "$work"
  on_host flatpak build-init "${app#/run/host}" "$APP_ID" \
    org.freedesktop.Sdk org.freedesktop.Platform "$RUNTIME"
  install -Dm755 "$dist/klap" "$app/files/bin/klap"
  install -Dm755 "$dist/klap-cli" "$app/files/bin/klap-cli"
  install -Dm644 "packaging/flatpak/$APP_ID.desktop" \
    "$app/files/share/applications/$APP_ID.desktop"
  install -Dm644 "packaging/flatpak/$APP_ID.metainfo.xml" \
    "$app/files/share/metainfo/$APP_ID.metainfo.xml"
  install -Dm644 LICENSE "$app/files/share/licenses/$APP_ID/LICENSE"
  for size in 32 128 256 512; do
    install -Dm644 "packaging/icon-$size.png" \
      "$app/files/share/icons/hicolor/${size}x$size/apps/$APP_ID.png"
  done
  # Catalogue où les logithèques (Bazaar, GNOME Logiciels) lisent le nom et
  # l'icône. Sans lui, elles affichent l'identifiant.
  on_host podman run --rm --security-opt label=disable -v "${app#/run/host}/files:/app" \
    "$IMAGE" appstreamcli compose --prefix=/ --origin="$APP_ID" --result-root=/app \
    --data-dir=/app/share/app-info/xmls --icons-dir=/app/share/app-info/icons/flatpak \
    --components="$APP_ID" /app
  [[ -s $app/files/share/app-info/xmls/$APP_ID.xml.gz ]] || die "catalogue AppStream absent"
  # Klap renomme dans le dossier choisi, où qu'il soit : d'où l'accès à l'hôte.
  on_host flatpak build-finish "${app#/run/host}" --command=klap \
    --share=network --share=ipc --socket=wayland --socket=fallback-x11 \
    --device=dri --filesystem=host --talk-name=org.freedesktop.secrets
  on_host flatpak build-export "$hroot/target/flatpak/repo" "${app#/run/host}" stable
  on_host flatpak build-bundle \
    --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
    "$hroot/target/flatpak/repo" "$hroot/target/dist/klap_${version}_x86_64.flatpak" \
    "$APP_ID" stable
}

check_publishable() {
  [[ -z $(git status --porcelain) ]] || die "le dépôt contient des changements non commités"
  git fetch --quiet origin main
  git merge-base --is-ancestor HEAD origin/main || die "HEAD n'est pas dans origin/main : poussez d'abord"
  local remote_tag
  remote_tag=$(git ls-remote --tags origin "refs/tags/$tag")
  [[ -z $remote_tag ]] || die "le tag $tag existe déjà sur GitHub"
  # Un brouillon n'a pas de tag : il faut aussi regarder les releases.
  local releases
  releases=$(gh release list --limit 200 --json tagName --jq '.[].tagName')
  ! grep -qxF "$tag" <<<"$releases" || die "une release $tag existe déjà"
}

draft() {
  check_publishable
  local commit
  commit=$(git rev-parse HEAD)
  build
  [[ $(git rev-parse HEAD) == "$commit" && -z $(git status --porcelain) ]] \
    || die "le dépôt a changé pendant la construction"
  step "Brouillon $tag"
  gh release create "$tag" --draft --target "$commit" --title "Klap $version" \
    --generate-notes "$dist"/*
  echo "À publier après vérification : gh release edit $tag --draft=false"
}

case ${1-} in
  build) build ;;
  draft) draft ;;
  *) die "usage : scripts/release.sh build|draft" ;;
esac
