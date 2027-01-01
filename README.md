# Klap

Klap liste les films, séries et animes d'un dossier, retrouve leurs titres sur
TMDB, TVDB et AniList, puis les renomme selon un format que vous choisissez.
Application de bureau en Rust pour Linux, Windows et macOS, avec une version en
ligne de commande.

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

Au premier lancement, ajoutez une clé TMDB (gratuite) dans **Réglages**, ou
choisissez TVDB comme source : TVDB et AniList ne demandent pas de clé. La clé est
gardée dans le trousseau du système. `KLAP_TMDB_KEY` la remplace si elle est définie.

Sous Linux, il faut un service de trousseau : oo7, gnome-keyring, ou KWallet avec
l'API Secret Service activée. Sans lui, la clé est oubliée à la fermeture.
Sous COSMIC (Fedora), oo7 est fourni mais peut être désactivé. Pour l'activer,
lancez cette commande, puis reconnectez-vous avec votre mot de passe :

```sh
systemctl --user enable --now oo7-daemon.service
```

### AppImage

Une AppImage n'installe rien : la fenêtre a donc une icône générique sous Wayland.
**Réglages → Menu des applications → Ajouter au menu** installe le lanceur et
l'icône dans `~/.local/share`. **Retirer du menu** les supprime.

## Sources

La source de chaque type se règle dans **Réglages**. Dans l'onglet **Recherche** du
panneau de détail, vous pouvez en changer pour une vidéo ou une série. **Utiliser
la fiche TMDB** ou **TVDB** y retrouve la même œuvre par ses identifiants.

Les deux sources ne découpent pas toujours les saisons pareillement : `Bleach S17E42`
sur TVDB est l'épisode `S02E42` de TMDB. Klap relie les épisodes par leur identifiant,
sinon par leur date de diffusion ou un découpage identique, et utilise les numéros de
la source choisie. Dans le doute, la vidéo reste à vérifier.

Klap lit TVDB sur son site public, sans clé. À savoir :

- Ces adresses ne sont pas documentées : un changement du site peut bloquer cette
  source jusqu'à une mise à jour de Klap. Une page incomprise donne une erreur,
  jamais un faux résultat.
- Les titres traduits demandent une page par épisode, à une requête par seconde.
  Ils sont ensuite gardés en cache.
- Les conditions de TVDB réservent son site à un usage personnel et non commercial.

## Format des noms

`/` crée un dossier. Une partie entre `<` et `>` disparaît si l'une de ses
variables est vide.

```
{title}< ({year})>
{series}/Saison {season:02}/{series} - S{season:02}-E{episode:02}< - {title}>
```

| Variable | Contenu |
|---|---|
| `{title}` | Titre du film ou de l'épisode |
| `{series}` | Titre de la série (séries et animes) |
| `{original_title}`, `{year}` | Titre original, année |
| `{season}`, `{episode}`, `{absolute}` | Numéros ; `:02` ajoute des zéros |
| `{resolution}`, `{source}`, `{codec}`, `{group}` | Lus dans le nom d'origine |

Chaque type a son dossier, **Films**, **Séries** ou **Animes**, dans le dossier
ouvert ou dans celui choisi dans **Réglages**. Ces noms sont modifiables.

Klap liste les vidéos placées directement dans le dossier ouvert. Cochez
**Inclure les sous-dossiers** pour voir aussi les autres, dont celles déjà rangées.

La case **Ranger dans des dossiers** est cochée par défaut. Décochée, seule la
dernière partie du format sert et chaque fichier reste dans son dossier.

## Métadonnées

Klap inscrit dans les fichiers MKV et WebM le titre, la série, la saison, l'épisode,
l'année de sortie du film ou de diffusion de l'épisode, le résumé et les identifiants TMDB, TVDB et IMDB connus. Les autres
étiquettes sont conservées. Les autres formats sont seulement renommés.

**Chaque vidéo à compléter est recopiée en entier**, ce qui peut être long. Une vidéo déjà à jour n'est pas recopiée. Pour
seulement renommer, décochez **Compléter les métadonnées des vidéos** dans
**Réglages**.

## Pistes audio et sous-titres

Dans **Réglages**, choisissez pour les films, les séries et les animes les langues
à garder et celle à lancer par défaut. Le panneau de détail permet une exception
par vidéo ou par série. Sans réglage ni choix, toutes les pistes sont gardées.

- Les fichiers MKV et WebM sont pris en charge, sans programme externe. Rien n'est
  réencodé : les pistes gardées sont recopiées telles quelles.
- La copie est relue et comparée avant de remplacer la vidéo. L'original est
  ensuite supprimé. **Réglages → Originaux des vidéos recopiées** permet de le mettre
  plutôt à la corbeille, qu'il faut alors vider pour récupérer la place.
- Il reste toujours au moins une piste audio, et rien n'est retiré si aucune piste
  n'est dans les langues voulues.
- **Annuler** rétablit les noms, pas les pistes ni les métadonnées.
  L'original ne peut être repris que s'il est dans la corbeille.
- Les exceptions faites à la main sont oubliées quand on rouvre le dossier.

## Ligne de commande

`klap-cli` utilise les réglages, la clé et l'historique de l'application.

```sh
klap-cli apercu ~/Vidéos --sous-dossiers   # montre les nouveaux noms, ne modifie rien
klap-cli renommer ~/Vidéos                 # montre le plan, puis demande confirmation
klap-cli renommer ~/Vidéos --oui --source tvdb --sans-metadonnees
klap-cli renommer ~/Vidéos --originaux corbeille
klap-cli chercher "Dark" --type serie
klap-cli historique
klap-cli annuler
klap-cli retablir                          # refait le dernier renommage annulé
```

`klap-cli renommer --help` liste toutes les options. `--json` donne une sortie pour
les scripts. Codes de sortie : 0 tout est fait, 1 erreur, 2 des vidéos sont à
vérifier ; celles-ci restent en place.

Le deb et le rpm installent les deux programmes. Avec Flatpak :
`flatpak run --command=klap-cli app.klap.Klap apercu ~/Vidéos`.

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
klap-cli ───────────┘
```

| Crate | Rôle |
|---|---|
| `klap-domain` | Règles pures : formats, correspondance, épisodes, conflits |
| `klap-application` | Cas d'usage et ports (traits) |
| `klap-infrastructure` | Disque, sources, cache, trousseau, journal, assemblage |
| `klap-ui` | Vues GPUI et traductions |
| `klap-app` | Binaire `klap` |
| `klap-cli` | Binaire `klap-cli` |

Pour ajouter une source, implémentez `MetadataProvider`. Pour changer d'IHM, seules
`klap-ui` et `klap-app` sont à remplacer.

## Vérifier

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
# Parcours de l'IHM hors écran, avec une image par étape :
KLAP_SCREENSHOTS=captures cargo test -p klap-app --test screens
# Appels réels aux sources (réseau ; clé lue dans KLAP_TMDB_KEY) :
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
