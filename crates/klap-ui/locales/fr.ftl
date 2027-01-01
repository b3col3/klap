nav-all = Tous
nav-movies = Films
nav-series = Séries
nav-animes = Animes
nav-review = À vérifier
nav-history = Historique
nav-settings = Réglages

open-folder = Ouvrir un dossier
rescan = Actualiser
undo = Annuler
cancel = Annuler
close = Fermer
search-files = Rechercher un fichier
no-folder = Aucun dossier ouvert

col-select = Sélection
col-current = Nom actuel
col-new = Nouveau nom
col-source = Source
col-status = Statut
select-all = Tout sélectionner
select-file = Sélectionner { $name }
files-table = Fichiers vidéo

series-episodes = { $count ->
    [one] 1 épisode
   *[other] { $count } épisodes
}
series-review = { $count } à vérifier
series-mixed = Plusieurs œuvres
series-fold = Replier { $name }
series-unfold = Déplier { $name }
select-series = Sélectionner tous les épisodes de { $name }

status-waiting = En attente
status-searching = Recherche…
status-ready = Prêt
status-unchanged = Déjà à jour
status-conflict = Conflit
status-incomplete = Incomplet
status-review = À vérifier
status-failed = Échec

welcome-title = Choisissez un dossier à trier
welcome-text = Klap reconnaît vos films, séries et animes, puis propose de nouveaux noms. Rien n'est modifié sans votre accord. Vous pouvez aussi déposer un dossier ici.
resume-folder = Reprendre « { $name } »
empty-title = Aucune vidéo ici
empty-text = Ce dossier ne contient aucun fichier vidéo reconnu.
empty-direct = Aucune vidéo n'est placée directement dans ce dossier. Cochez « Inclure les sous-dossiers » pour chercher plus loin.
subfolders = Inclure les sous-dossiers
no-result-title = Aucun résultat
no-result-text = Modifiez la recherche ou le filtre.
scanning = Analyse du dossier…

key-missing-title = Il manque une clé TMDB
key-missing-text = Elle est gratuite. Sans elle, choisissez TVDB comme source dans les réglages.
key-missing-action = Ajouter la clé

organize = Ranger dans des dossiers
organize-into = vers { $path }
organize-off = Les fichiers restent dans leur dossier actuel.
progress = Identification : { $done } sur { $total }
selected = { $count ->
    [0] Aucune vidéo prête
    [one] 1 vidéo prête
   *[other] { $count } vidéos prêtes
}
rename = Renommer
confirm-title = { $count ->
    [one] Renommer 1 vidéo ?
   *[other] Renommer { $count } vidéos ?
}
confirm-organize = Les fichiers seront renommés et rangés dans { $path }. Vous pourrez annuler.
confirm-in-place = Les fichiers seront renommés sans changer de dossier. Vous pourrez annuler.
renamed = { $count ->
    [0] Aucune vidéo renommée
    [one] 1 vidéo renommée
   *[other] { $count } vidéos renommées
}
rename-failures = { $count ->
    [one] 1 fichier n'a pas pu être renommé : { $first }
   *[other] { $count } fichiers n'ont pas pu être renommés. Premier : { $first }
}
undone = { $count ->
    [one] 1 fichier a retrouvé son nom
   *[other] { $count } fichiers ont retrouvé leur nom
}
redone = { $count ->
    [one] 1 fichier a repris son nouveau nom
   *[other] { $count } fichiers ont repris leur nouveau nom
}
nothing-to-undo = Rien à annuler
error-title = Une erreur est survenue

detail-title = Détail
detail-empty = Sélectionnez un fichier pour voir son détail.
detail-kind = Type
detail-source = Source
detail-switch = Utiliser la fiche { $provider }
detail-no-link = Aucune fiche { $provider } n'est reliée à cette œuvre. Le choix actuel est conservé.
detail-tags = Les métadonnées de la vidéo seront complétées.
tab-search = Recherche
tab-tracks = Pistes
kind-movie = Film
kind-series = Série
kind-anime = Anime
detail-season = Saison
detail-episodes = Épisodes
detail-apply = Appliquer
detail-absolute = Saison vide : numérotation absolue
detail-search = Chercher un autre titre
detail-search-action = Chercher
detail-whole-series = Appliquer aux { $count } épisodes de la série
detail-series-help = Le type et l'œuvre choisis valent pour tous les épisodes.
detail-candidates = Propositions
detail-choose = Choisir
detail-chosen = Choisi
sheet-view = Voir la fiche
sheet-titles = Autres titres
sheet-no-overview = Aucun résumé disponible.
sheet-open = Ouvrir sur { $provider }
sheet-close = Fermer
detail-no-candidate = Aucune proposition. Essayez un autre titre.
detail-no-anime = Aucun anime ne correspond. Essayez un autre titre ou un autre type.
detail-poster = Affiche de { $title }
detail-companions = { $count ->
    [one] 1 fichier associé suivra (sous-titres, nfo)
   *[other] { $count } fichiers associés suivront (sous-titres, nfo)
}

review-no-title = Aucun titre n'a été trouvé dans le nom du fichier.
review-no-candidate = Aucune œuvre ne correspond à ce titre.
review-single = Une seule œuvre trouvée, mais son titre est différent. Vérifiez-la, puis choisissez-la.
review-uncertain = Plusieurs œuvres sont possibles. Choisissez la bonne.
review-no-number = Le numéro d'épisode est introuvable dans le nom du fichier.
review-episode = L'épisode { $number } de la saison { $season } est introuvable dans la source.
review-episode-absolute = L'épisode n° { $number } est introuvable dans la source.

error-missing-key = Il manque la clé { $provider }.
error-unauthorized = La clé { $provider } est refusée. Vérifiez-la dans les réglages.
error-rate = { $provider } limite les requêtes. Réessayez dans une minute.
error-network = { $provider } est injoignable ({ $detail }).
error-invalid = Réponse inattendue de { $provider } ({ $detail }).

conflict-duplicate = Un autre fichier sélectionné recevrait le même nom.
conflict-exists = Un fichier porte déjà ce nom : { $path }

template-empty = Le format est vide.
template-unknown = Variable inconnue : { $name }
template-unavailable = { $name } n'existe pas pour ce type.
template-width = Format de nombre invalide : { $name }
template-unclosed = « { $char } » n'est pas refermé.
template-unexpected = « { $char } » est mal placé.
template-component = Un dossier ou un fichier n'a pas de nom.
template-constant = Le nom du fichier doit contenir au moins une variable.
render-missing = Il manque une valeur pour { $name }.
render-empty = Le nom obtenu est vide.

settings-formats = Formats de nommage
settings-formats-help = « / » crée un dossier. Une partie entre « < » et « > » disparaît si une de ses variables est vide.
settings-variables = Variables : { $names }
settings-example = Exemple : { $name }
settings-reset = Rétablir
settings-folder = Dossier de rangement
settings-folder-default = Le dossier analysé
settings-folder-choose = Choisir un dossier
settings-folder-help = Chaque type a son dossier. Laissez vide pour ranger directement dans le dossier ci-dessus.
settings-tags = Métadonnées
settings-tags-write = Compléter les métadonnées des vidéos
settings-tags-help = Klap inscrit le titre, la saison, l'épisode, l'année, le résumé et les identifiants dans les fichiers MKV et WebM. Chaque vidéo à compléter est recopiée en entier. Une vidéo déjà à jour n'est pas recopiée.
settings-originals = Originaux des vidéos recopiées
originals-delete = Supprimer définitivement
originals-trash = Mettre à la corbeille
settings-originals-help = Klap recopie une vidéo pour compléter ses métadonnées ou retirer des pistes. L'original n'est retiré qu'une fois la copie relue et vérifiée. La corbeille permet de le reprendre, mais garde la place occupée.
settings-sources = Sources
settings-source-movie = Films
settings-source-series = Séries
settings-source-anime = Épisodes d'animes
settings-anilist = AniList reconnaît les animes et leurs titres alternatifs, sans clé.
settings-keys = Clé API
settings-key-tmdb = Clé ou jeton TMDB
settings-key-help = La clé est gardée dans le trousseau du système. TVDB et AniList n'en demandent pas.
settings-key-get = Obtenir une clé
settings-save = Enregistrer
settings-saved = Clé enregistrée
settings-key-volatile = Aucun trousseau système disponible : les clés seront oubliées à la fermeture. Sous Linux, activez un service de trousseau (oo7, gnome-keyring ou KWallet). ({ $detail })
settings-display = Affichage
settings-title-language = Langue des titres
settings-ui-language = Langue de l'interface
settings-theme = Thème
theme-system = Système
theme-light = Clair
theme-dark = Sombre
language-system = Système
settings-menu = Menu des applications
menu-absent = Ajoute Klap au menu des applications et donne son icône à la fenêtre. Le lanceur désigne l'emplacement actuel de l'AppImage : placez-la d'abord où vous voulez la garder.
menu-installed = Klap est dans le menu des applications.
menu-outdated = Le lanceur ne correspond plus à cette AppImage, qui a été déplacée ou remplacée.
menu-foreign = Un autre lanceur nommé klap.desktop existe déjà. Klap n'y touche pas.
menu-add = Ajouter au menu
menu-update = Mettre à jour
menu-remove = Retirer du menu
menu-added = Klap est dans le menu. Relancez-le pour voir son icône.
menu-removed = Klap n'est plus dans le menu.
menu-failed = Le menu n'a pas pu être modifié : { $detail }
settings-about = À propos
about-text = Klap { $version }
about-tmdb = Ce produit utilise l'API TMDB mais n'est ni approuvé ni certifié par TMDB.
about-tvdb = Métadonnées fournies par TheTVDB. Pensez à compléter les informations manquantes ou à vous abonner.
about-anilist = Les titres d'animes proviennent d'AniList.

history-empty-title = Aucun renommage
history-empty-text = Vos renommages apparaîtront ici et pourront être annulés, puis rétablis.
history-undone = Annulé
history-redone = Annulé, puis rétabli
history-redo = Rétablir
history-undo-last = Annuler le dernier renommage
history-count = { $count ->
    [one] 1 fichier
   *[other] { $count } fichiers
}
history-more = et { $count } de plus

col-tracks = Pistes
tracks-kept = { $audio } audio · { $subtitles } ST
tracks-mixed = Différentes
tracks-audio = Audio
tracks-subtitles = Sous-titres
tracks-launch = Par défaut
tracks-launch-label = Lancer par défaut : { $name }
tracks-none = Aucune piste
tracks-no-subtitle = Aucun sous-titre
tracks-forced = forcés
tracks-sdh = malentendants
tracks-described = audiodescription
tracks-commentary = commentaire
tracks-unknown = Langue inconnue
tracks-partial = { $count } épisodes sur { $total }
tracks-reset = Revenir aux réglages
tracks-unsupported = Klap ne modifie que les pistes des fichiers MKV et WebM.
tracks-unreadable = Pistes illisibles ({ $detail }).
tracks-progress = Copie : vidéo { $done } sur { $total }
tracks-stopped = Arrêté. Les vidéos restantes n'ont pas changé.
tracks-done = { $count ->
    [one] 1 vidéo recopiée. { $originals ->
        [delete] L'original a été supprimé.
       *[trash] L'original est dans la corbeille.
    }
   *[other] { $count } vidéos recopiées. { $originals ->
        [delete] Les originaux ont été supprimés.
       *[trash] Les originaux sont dans la corbeille.
    }
}
tracks-failures = { $count ->
    [one] 1 vidéo n'a pas pu être recopiée : { $first }
   *[other] { $count } vidéos n'ont pas pu être recopiées. Première : { $first }
}
stop = Arrêter
decimal-separator = ,
confirm-title-tracks = { $count ->
    [one] Traiter 1 vidéo ?
   *[other] Traiter { $count } vidéos ?
}
confirm-tracks = { $videos ->
    [one] 1 vidéo sera recopiée
   *[other] { $videos } vidéos seront recopiées
} : { $tags ->
    [0] métadonnées inchangées
    [one] métadonnées complétées dans 1 vidéo
   *[other] métadonnées complétées dans { $tags } vidéos
}, { $tracks ->
    [0] aucune piste retirée
    [one] 1 piste retirée
   *[other] { $tracks } pistes retirées
}. Il faut environ { $size } Go libres. { $originals ->
    [delete] Les originaux seront supprimés définitivement
   *[trash] Les originaux iront à la corbeille
} : « Annuler » rétablit les noms, pas le contenu des vidéos.
settings-tracks = Pistes audio et sous-titres
settings-tracks-help = Cochez les langues à garder ; sans coche, tout est gardé. Seules les vidéos MKV et WebM qui ont plusieurs pistes sont concernées, et si aucune langue ne convient, rien n'est retiré.
settings-tracks-audio = Audio à garder
settings-tracks-subtitles = Sous-titres à garder
settings-tracks-launch = Lancer par défaut
settings-tracks-unchanged = Comme dans la vidéo
settings-tracks-auto = Les sous-titres complets ne se lancent que si l'audio est dans une autre langue. Sinon, seuls les sous-titres forcés se lancent.
