# Klap

Klap liste les films, séries et animes d'un dossier, retrouve leurs titres sur
TMDB, TVDB et AniList, puis les renomme selon un format que vous choisissez.
Application de bureau en Rust pour Linux, Windows et macOS.

- **Rien n'est modifié sans votre accord** : aperçu, confirmation, annulation.
- **Aucun fichier n'est écrasé** : un nom déjà pris bloque la ligne concernée.
- Les sous-titres et fichiers `.nfo` suivent leur vidéo.
- Les cas douteux vont dans « À vérifier » au lieu d'être devinés.

## Compiler et lancer

Il faut Rust 1.100 ou plus récent. Sous Fedora :

```sh
sudo dnf install gcc pkgconf-pkg-config fontconfig-devel wayland-devel \
  libxkbcommon-devel libxcb-devel libxkbcommon-x11-devel vulkan-loader
cargo run --release -p klap-app
```

Au premier lancement, ajoutez une clé TMDB (gratuite) dans **Réglages**. TVDB est
facultatif et AniList ne demande pas de clé. Les clés sont gardées dans le
trousseau du système. `KLAP_TMDB_KEY`, `KLAP_TVDB_KEY` et `KLAP_TVDB_PIN` les
remplacent si elles sont définies.

Sous Linux, il faut un service de trousseau : oo7, gnome-keyring, ou KWallet avec
l'API Secret Service activée. Sans lui, les clés sont oubliées à la fermeture.
Sous COSMIC (Fedora), oo7 est fourni mais peut être désactivé. Pour l'activer,
lancez cette commande, puis reconnectez-vous avec votre mot de passe :

```sh
systemctl --user enable --now oo7-daemon.service
```

### AppImage

Une AppImage n'installe rien : la fenêtre a donc une icône générique sous Wayland.
**Réglages → Menu des applications → Ajouter au menu** installe le lanceur et
l'icône dans `~/.local/share`. **Retirer du menu** les supprime.

## Format des noms

`/` crée un dossier. Une partie entre `<` et `>` disparaît si l'une de ses
variables est vide.

```
{title}< ({year})>/{title}< ({year})>
{series}/Saison {season:02}/{series} - S{season:02}E{episode:02}< - {title}>
```

| Variable | Contenu |
|---|---|
| `{title}` | Titre du film ou de l'épisode |
| `{series}` | Titre de la série (séries et animes) |
| `{original_title}`, `{year}` | Titre original, année |
| `{season}`, `{episode}`, `{absolute}` | Numéros ; `:02` ajoute des zéros |
| `{resolution}`, `{source}`, `{codec}`, `{group}` | Lus dans le nom d'origine |

Klap liste les vidéos placées directement dans le dossier ouvert. Cochez
**Inclure les sous-dossiers** pour voir aussi les autres, dont celles déjà rangées.

La case **Ranger dans des dossiers** est cochée par défaut. Décochée, seule la
dernière partie du format sert et chaque fichier reste dans son dossier.

## Pistes audio et sous-titres

Dans **Réglages**, choisissez pour les films, les séries et les animes les langues
à garder et celle à lancer par défaut. Le panneau de détail permet une exception
par vidéo ou par série. Sans réglage ni choix, aucune vidéo n'est modifiée.

- Les fichiers MKV et WebM sont pris en charge, sans programme externe. Rien n'est
  réencodé : les pistes gardées sont recopiées telles quelles.
- La copie est relue et comparée avant de remplacer la vidéo. L'original part à la
  corbeille, qu'il faut vider pour récupérer la place.
- Il reste toujours au moins une piste audio, et rien n'est retiré si aucune piste
  n'est dans les langues voulues.
- **Annuler** rétablit les noms, pas les pistes : reprenez l'original dans la
  corbeille.
- Les exceptions faites à la main sont oubliées quand on rouvre le dossier.

## Raccourcis

| Touche | Action |
|---|---|
| `Ctrl+O` | Ouvrir un dossier |
| `F5` ou `Ctrl+R` | Actualiser |
| `Ctrl+F` | Rechercher |
| `Espace` | Cocher la ligne active (toute la série sur sa ligne) |
| `←` / `→` | Replier / déplier une série |
| `Ctrl+Entrée` | Renommer |
| `Ctrl+Z` | Annuler le dernier renommage |

Sous macOS, `Cmd` remplace `Ctrl`.

## Architecture

```
klap-app ──► klap-ui ─────────────► klap-application ──► klap-domain
    └──────► klap-infrastructure ─────────┘
```

| Crate | Rôle |
|---|---|
| `klap-domain` | Règles pures : formats, correspondance, épisodes, conflits |
| `klap-application` | Cas d'usage et ports (traits) |
| `klap-infrastructure` | Disque, API, cache, trousseau, journal |
| `klap-ui` | Vues GPUI et traductions |
| `klap-app` | Assemblage et binaire `klap` |

Pour ajouter une source, implémentez `MetadataProvider`. Pour changer d'IHM, seules
`klap-ui` et `klap-app` sont à remplacer.

## Vérifier

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
# Parcours de l'IHM hors écran, avec une image par étape :
KLAP_SCREENSHOTS=captures cargo test -p klap-app --test screens
# Appels réels aux sources (réseau ; clés lues dans KLAP_TMDB_KEY et KLAP_TVDB_KEY) :
cargo test -p klap-infrastructure --test live -- --ignored
```

La CI GitHub est désactivée : `scripts/release.sh build` fait ces vérifications en
local, sauf les appels réels. Pour la réactiver : `gh workflow enable ci.yml`. Les
installateurs Windows et macOS se créent en lançant **Packages** depuis l'onglet
**Actions**.

## Publier une version

Sans GitHub Actions, pour Linux x86_64 seulement. Il faut Podman, `gh` connecté et
le SDK Flatpak : `flatpak install flathub org.freedesktop.Sdk//26.08`.

```sh
scripts/release.sh build   # vérifie, puis crée AppImage, deb, rpm et flatpak dans target/dist
scripts/release.sh draft   # build, puis release GitHub en brouillon
gh release edit v0.1.0 --draft=false   # publie ; GitHub crée alors le tag
```

La version vient de `Cargo.toml`. Pour `draft`, le commit doit déjà être poussé sur
`main`.

## Licence

Klap est distribué sous [GPL-3.0](LICENSE).

## Crédits

Ce produit utilise l'API TMDB mais n'est ni approuvé ni certifié par TMDB.
Métadonnées fournies par [TheTVDB](https://thetvdb.com) et
[AniList](https://anilist.co).
