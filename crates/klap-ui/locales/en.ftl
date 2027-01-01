nav-all = All
nav-movies = Movies
nav-series = Series
nav-animes = Anime
nav-review = To review
nav-history = History
nav-settings = Settings

open-folder = Open folder
rescan = Refresh
undo = Undo
cancel = Cancel
close = Close
search-files = Search files
no-folder = No folder open

col-select = Selection
col-current = Current name
col-new = New name
col-source = Source
col-status = Status
select-all = Select all
select-file = Select { $name }
files-table = Video files

series-episodes = { $count ->
    [one] 1 episode
   *[other] { $count } episodes
}
series-review = { $count } to review
series-mixed = Several titles
series-fold = Collapse { $name }
series-unfold = Expand { $name }
select-series = Select every episode of { $name }

status-waiting = Waiting
status-searching = Searching…
status-ready = Ready
status-unchanged = Up to date
status-conflict = Conflict
status-incomplete = Incomplete
status-review = To review
status-failed = Failed

welcome-title = Choose a folder to sort
welcome-text = Klap recognises your movies, series and anime, then suggests new names. Nothing changes without your approval. You can also drop a folder here.
resume-folder = Resume “{ $name }”
empty-title = No videos here
empty-text = This folder contains no recognised video files.
empty-direct = No video sits directly in this folder. Tick “Include subfolders” to look further.
subfolders = Include subfolders
no-result-title = No results
no-result-text = Change the search or the filter.
scanning = Scanning folder…

key-missing-title = A TMDB key is missing
key-missing-text = It is free. Without it, choose TVDB as the source in the settings.
key-missing-action = Add key

organize = Organise into folders
organize-into = in { $path }
organize-off = Files stay in their current folder.
progress = Identifying: { $done } of { $total }
selected = { $count ->
    [0] No videos ready
    [one] 1 video ready
   *[other] { $count } videos ready
}
rename = Rename
confirm-title = { $count ->
    [one] Rename 1 video?
   *[other] Rename { $count } videos?
}
confirm-organize = Files will be renamed and organised in { $path }. You can undo this.
confirm-in-place = Files will be renamed without changing folder. You can undo this.
renamed = { $count ->
    [0] No videos renamed
    [one] 1 video renamed
   *[other] { $count } videos renamed
}
rename-failures = { $count ->
    [one] 1 file could not be renamed: { $first }
   *[other] { $count } files could not be renamed. First: { $first }
}
undone = { $count ->
    [one] 1 file has its old name back
   *[other] { $count } files have their old names back
}
redone = { $count ->
    [one] 1 file has its new name back
   *[other] { $count } files have their new names back
}
nothing-to-undo = Nothing to undo
error-title = Something went wrong

detail-title = Details
detail-empty = Select a file to see its details.
detail-kind = Type
detail-source = Source
detail-switch = Use the { $provider } entry
detail-no-link = No { $provider } entry is linked to this title. The current choice is kept.
detail-tags = The video's metadata will be completed.
tab-search = Search
tab-tracks = Tracks
kind-movie = Movie
kind-series = Series
kind-anime = Anime
detail-season = Season
detail-episodes = Episodes
detail-apply = Apply
detail-absolute = Empty season: absolute numbering
detail-search = Search another title
detail-search-action = Search
detail-whole-series = Apply to all { $count } episodes of the series
detail-series-help = The chosen type and title apply to every episode.
detail-candidates = Suggestions
detail-choose = Choose
sheet-view = View details
sheet-titles = Other titles
sheet-no-overview = No summary available.
sheet-open = Open on { $provider }
sheet-close = Close
detail-chosen = Chosen
detail-no-candidate = No suggestions. Try another title.
detail-no-anime = No anime matches. Try another title or another type.
detail-poster = Poster of { $title }
detail-companions = { $count ->
    [one] 1 related file will follow (subtitles, nfo)
   *[other] { $count } related files will follow (subtitles, nfo)
}

review-no-title = No title was found in the file name.
review-no-candidate = Nothing matches this title.
review-single = Only one title was found, but its name differs. Check it, then choose it.
review-uncertain = Several titles are possible. Choose the right one.
review-no-number = No episode number was found in the file name.
review-episode = Episode { $number } of season { $season } was not found in the source.
review-episode-absolute = Episode no. { $number } was not found in the source.

error-missing-key = The { $provider } key is missing.
error-unauthorized = The { $provider } key was rejected. Check it in the settings.
error-rate = { $provider } is limiting requests. Try again in a minute.
error-network = { $provider } cannot be reached ({ $detail }).
error-invalid = Unexpected response from { $provider } ({ $detail }).

conflict-duplicate = Another selected file would get the same name.
conflict-exists = A file already has this name: { $path }

template-empty = The format is empty.
template-unknown = Unknown variable: { $name }
template-unavailable = { $name } does not exist for this type.
template-width = Invalid number format: { $name }
template-unclosed = “{ $char }” is not closed.
template-unexpected = “{ $char }” is misplaced.
template-component = A folder or file has no name.
template-constant = The file name must contain at least one variable.
render-missing = No value for { $name }.
render-empty = The resulting name is empty.

settings-formats = Naming formats
settings-formats-help = “/” creates a folder. A part between “<” and “>” disappears if one of its variables is empty.
settings-variables = Variables: { $names }
settings-example = Example: { $name }
settings-reset = Reset
settings-folder = Library folder
settings-folder-default = The scanned folder
settings-folder-choose = Choose folder
settings-folder-help = Each type has its own folder. Leave empty to use the folder above directly.
settings-tags = Metadata
settings-tags-write = Complete video metadata
settings-tags-help = Klap writes the title, season, episode, year, summary and identifiers into MKV and WebM files. Each video to complete is copied in full. A video that is already up to date is not copied.
settings-originals = Originals of copied videos
originals-delete = Delete permanently
originals-trash = Move to the trash
settings-originals-help = Klap copies a video to complete its metadata or remove tracks. The original is only removed once the copy has been read back and checked. The trash lets you recover it, but keeps using the space.
settings-sources = Sources
settings-source-movie = Movies
settings-source-series = Series
settings-source-anime = Anime episodes
settings-anilist = AniList recognises anime and their alternative titles, without a key.
settings-keys = API key
settings-key-tmdb = TMDB key or token
settings-key-help = The key is kept in the system keyring. TVDB and AniList do not need one.
settings-key-get = Get a key
settings-save = Save
settings-saved = Key saved
settings-key-volatile = No system keyring is available: keys will be forgotten on exit. On Linux, enable a keyring service (oo7, gnome-keyring or KWallet). ({ $detail })
settings-display = Display
settings-title-language = Title language
settings-ui-language = Interface language
settings-theme = Theme
theme-system = System
theme-light = Light
theme-dark = Dark
language-system = System
settings-menu = Applications menu
menu-absent = Adds Klap to the applications menu and gives the window its icon. The launcher points to where the AppImage is now, so first put it where you want to keep it.
menu-installed = Klap is in the applications menu.
menu-outdated = The launcher no longer matches this AppImage, which was moved or replaced.
menu-foreign = Another launcher named klap.desktop already exists. Klap leaves it alone.
menu-add = Add to menu
menu-update = Update
menu-remove = Remove from menu
menu-added = Klap is in the menu. Restart it to see its icon.
menu-removed = Klap is no longer in the menu.
menu-failed = The menu could not be changed: { $detail }
settings-about = About
about-text = Klap { $version }
about-tmdb = This product uses the TMDB API but is not endorsed or certified by TMDB.
about-tvdb = Metadata provided by TheTVDB. Please consider adding missing information or subscribing.
about-anilist = Anime titles come from AniList.

history-empty-title = No renames yet
history-empty-text = Your renames will appear here and can be undone, then redone.
history-undone = Undone
history-redone = Undone, then redone
history-redo = Redo
history-undo-last = Undo last rename
history-count = { $count ->
    [one] 1 file
   *[other] { $count } files
}
history-more = and { $count } more

col-tracks = Tracks
tracks-kept = { $audio } audio · { $subtitles } sub
tracks-mixed = Mixed
tracks-audio = Audio
tracks-subtitles = Subtitles
tracks-launch = Default
tracks-launch-label = Play by default: { $name }
tracks-none = No track
tracks-no-subtitle = No subtitles
tracks-forced = forced
tracks-sdh = hard of hearing
tracks-described = audio description
tracks-commentary = commentary
tracks-unknown = Unknown language
tracks-partial = { $count } of { $total } episodes
tracks-reset = Back to settings
tracks-unsupported = Klap only changes tracks in MKV and WebM files.
tracks-unreadable = Tracks cannot be read ({ $detail }).
tracks-progress = Copying: video { $done } of { $total }
tracks-stopped = Stopped. The remaining videos are unchanged.
tracks-done = { $count ->
    [one] 1 video copied. { $originals ->
        [delete] The original was deleted.
       *[trash] The original is in the trash.
    }
   *[other] { $count } videos copied. { $originals ->
        [delete] The originals were deleted.
       *[trash] The originals are in the trash.
    }
}
tracks-failures = { $count ->
    [one] 1 video could not be copied: { $first }
   *[other] { $count } videos could not be copied. First: { $first }
}
stop = Stop
decimal-separator = .
confirm-title-tracks = { $count ->
    [one] Process 1 video?
   *[other] Process { $count } videos?
}
confirm-tracks = { $videos ->
    [one] 1 video will be copied
   *[other] { $videos } videos will be copied
}: { $tags ->
    [0] metadata unchanged
    [one] metadata completed in 1 video
   *[other] metadata completed in { $tags } videos
}, { $tracks ->
    [0] no track removed
    [one] 1 track removed
   *[other] { $tracks } tracks removed
}. About { $size } GB of free space is needed. { $originals ->
    [delete] The originals will be permanently deleted
   *[trash] The originals go to the trash
}: “Undo” restores names, not video contents.
settings-tracks = Audio and subtitle tracks
settings-tracks-help = Tick the languages to keep; with none ticked, everything is kept. Only MKV and WebM videos with several tracks are affected, and if no language fits, nothing is removed.
settings-tracks-audio = Audio to keep
settings-tracks-subtitles = Subtitles to keep
settings-tracks-launch = Play by default
settings-tracks-unchanged = As in the video
settings-tracks-auto = Full subtitles only play when the audio is in another language. Otherwise, only forced subtitles play.
