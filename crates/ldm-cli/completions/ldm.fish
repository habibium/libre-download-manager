# Completion of ldm for fish.

function __ldm_known
    command ldm complete $argv[1] 2>/dev/null
end

function __ldm_torrents
    __fish_complete_suffix .torrent
end

function __ldm_setting_is
    set -l words (commandline -opc)
    test (count $words) -eq 3; and test "$words[2]" = settings; and contains -- $words[3] $argv
end

# The command, without anything after it.
function __ldm_is_bare
    set -l words (commandline -opc)
    test (count $words) -eq 2; and contains -- $words[2] $argv
end

# The command is the first word, whatever a link or an option after it looks like.
function __ldm_is
    set -l words (commandline -opc)
    test (count $words) -ge 2; and contains -- $words[2] $argv
end

complete -c ldm -f
complete -c ldm -n __fish_use_subcommand -s h -l help -d 'Show the help'
complete -c ldm -n __fish_use_subcommand -s V -l version -d 'Show the version'
complete -c ldm -n __fish_use_subcommand -a add -d 'Start downloading'
complete -c ldm -n __fish_use_subcommand -a video -d 'Get a video or its sound from a web page'
complete -c ldm -n __fish_use_subcommand -a links -d 'Show or add what a web page leads to'
complete -c ldm -n __fish_use_subcommand -a list -d 'Show all downloads'
complete -c ldm -n __fish_use_subcommand -a tui -d 'Open the full screen'
complete -c ldm -n __fish_use_subcommand -a follow -d 'Show live progress'
complete -c ldm -n __fish_use_subcommand -a info -d 'Show speed, parts, sources and dates'
complete -c ldm -n __fish_use_subcommand -a stats -d 'Show how much was downloaded'
complete -c ldm -n __fish_use_subcommand -a pause -d Pause
complete -c ldm -n __fish_use_subcommand -a resume -d 'Continue, or retry a failed one'
complete -c ldm -n __fish_use_subcommand -a cancel -d 'Stop and delete the partial data'
complete -c ldm -n __fish_use_subcommand -a remove -d 'Drop from the list'
complete -c ldm -n __fish_use_subcommand -a clear -d 'Drop finished downloads from the list'
complete -c ldm -n __fish_use_subcommand -a rename -d 'Give the file another name'
complete -c ldm -n __fish_use_subcommand -a move -d 'Move the file to another folder'
complete -c ldm -n __fish_use_subcommand -a renew -d 'Go on with a new link'
complete -c ldm -n __fish_use_subcommand -a unpack -d 'Unpack a finished archive'
complete -c ldm -n __fish_use_subcommand -a files -d 'List or choose the files of a torrent'
complete -c ldm -n __fish_use_subcommand -a start -d 'Start now or at a certain time'
complete -c ldm -n __fish_use_subcommand -a queue -d 'Change the place among waiting downloads'
complete -c ldm -n __fish_use_subcommand -a priority -d 'Start earlier or later than others'
complete -c ldm -n __fish_use_subcommand -a limit -d 'Limit the speed of a download'
complete -c ldm -n __fish_use_subcommand -a slow -d 'Switch to the lower limit for all'
complete -c ldm -n __fish_use_subcommand -a when-done -d 'Sleep or shut down after everything'
complete -c ldm -n __fish_use_subcommand -a settings -d 'Show or change the settings'
complete -c ldm -n __fish_use_subcommand -a category -d 'Show or change the categories'
complete -c ldm -n __fish_use_subcommand -a login -d 'Show or save names and passwords for servers'
complete -c ldm -n __fish_use_subcommand -a proxy -d 'Show or change the proxy'
complete -c ldm -n __fish_use_subcommand -a video-tools -d 'Show, get or delete the programs for videos'
complete -c ldm -n __fish_use_subcommand -a stop -d 'Stop the background engine'

complete -c ldm -n '__ldm_is info follow pause resume cancel remove priority files unpack start move' -k -a '(__ldm_known ids)'
complete -c ldm -n '__ldm_is_bare limit queue rename renew' -k -a '(__ldm_known ids)'
complete -c ldm -n '__ldm_is pause resume cancel' -a all -d 'Every download'
complete -c ldm -n '__ldm_is priority' -a 'high normal low' -d Priority
complete -c ldm -n '__ldm_is limit; and not __ldm_is_bare limit' -a unlimited
complete -c ldm -n '__ldm_is queue; and not __ldm_is_bare queue' -a 'first up down last'
complete -c ldm -n '__ldm_is move; and not __ldm_is_bare move' -a '(__fish_complete_directories)'
complete -c ldm -n '__ldm_is remove' -l delete-file -d 'Also delete the finished file'
complete -c ldm -n '__ldm_is list info files stats settings add video links slow when-done category login proxy video-tools' -l json -d 'Print as JSON'
complete -c ldm -n '__ldm_is files' -l select -x -a all -d 'Numbers such as 1,3-5 or all'
complete -c ldm -n '__ldm_is stats' -l days -x -a '7 14 31' -d 'How many days'
complete -c ldm -n '__ldm_is add tui files' -a '(__ldm_torrents)'
complete -c ldm -n '__ldm_is start' -l now -d 'At once'
complete -c ldm -n '__ldm_is start' -l at -x -d 'Not before this time, such as 02:00'
complete -c ldm -n '__ldm_is_bare slow' -a 'on off'
complete -c ldm -n '__ldm_is_bare when-done' -a 'sleep shut-down nothing'
complete -c ldm -n '__ldm_is_bare video-tools' -a 'install remove'
complete -c ldm -n '__ldm_is add video links renew start settings category login proxy' -s h -l help -d 'Show the options'

set -l place '__ldm_is add video links'
complete -c ldm -n $place -s d -l dir -x -a '(__fish_complete_directories)' -d 'Where to save'
complete -c ldm -n $place -l folder -x -d 'Put them into a folder with this name'
complete -c ldm -n $place -l category -x -a '(__ldm_known categories)' -d 'Treat them as this category'
complete -c ldm -n $place -s p -l priority -x -a 'high normal low' -d Priority
complete -c ldm -n $place -l limit -x -d 'Speed limit such as 500k'
complete -c ldm -n $place -l at -x -d 'Do not start before this time, such as 02:00'
complete -c ldm -n $place -l now -d 'Start at once'
complete -c ldm -n $place -l paused -d 'Add without starting'
complete -c ldm -n $place -l again -d 'Add it even while it is still being loaded'
complete -c ldm -n $place -s f -l follow -d 'Show progress until the downloads finish'
complete -c ldm -n '__ldm_is add links' -l unpack -d 'Unpack archives when they are complete'
complete -c ldm -n '__ldm_is add links' -l no-unpack -d 'Do not unpack archives'
complete -c ldm -n '__ldm_is video links' -l cookies -r -F -d 'cookies.txt with the login of the browser'
complete -c ldm -n '__ldm_is video links' -l items -x -d 'Only these, such as 1-5,8'
complete -c ldm -n '__ldm_is add video' -s o -l output -r -F -d 'File name'

set -l add '__ldm_is add'
complete -c ldm -n $add -s i -l from-file -r -F -d 'Add the links in this file'
complete -c ldm -n $add -s c -l connections -x -d 'Connections for this download'
complete -c ldm -n $add -l literal -d 'Brackets in a link are no pattern'
complete -c ldm -n $add -l checksum -x -d 'Check the finished file'
complete -c ldm -n $add -l mirror -x -d 'Another address of the same file'
complete -c ldm -n $add -l files -x -d 'What to download from a torrent, such as 1,3-5'

set -l identity '__ldm_is add renew'
complete -c ldm -n $identity -s H -l header -x -d 'Extra request header'
complete -c ldm -n $identity -l cookie -x -d 'Cookies, or @file'
complete -c ldm -n $identity -l referer -x -d 'Page that links to the file'
complete -c ldm -n $identity -l user-agent -x -d 'Browser identification to send'
complete -c ldm -n '__ldm_is renew' -l from-browser -d 'Take it from the next click in the browser'

set -l video '__ldm_is video'
complete -c ldm -n $video -s q -l quality -x -a 'best 2160 1440 1080 720 480 360' -d 'At most so many lines'
complete -c ldm -n $video -l compatible -d 'An MP4 that plays everywhere'
complete -c ldm -n $video -l audio -d 'Only the sound'
complete -c ldm -n $video -l mp3 -d 'Only the sound, as MP3'
complete -c ldm -n $video -l subs -x -a none -d 'Subtitles such as en,bn'
complete -c ldm -n $video -l list -d 'Show what there is, and download nothing'

set -l links '__ldm_is links'
complete -c ldm -n $links -l add -d 'Download them'
complete -c ldm -n $links -s t -l type -x -a '(__ldm_known categories) torrent file page all' -d 'Only these types'
complete -c ldm -n $links -s m -l match -x -d 'Only those with this text'

complete -c ldm -n '__ldm_is_bare category' -a '(__ldm_known categories)'
complete -c ldm -n '__ldm_is category' -l types -x -d 'What belongs to it, such as mp4,mkv'
complete -c ldm -n '__ldm_is category' -l folder -x -a '(__fish_complete_directories)' -d 'Where it goes'
complete -c ldm -n '__ldm_is category' -l name -x -d 'Call it something else'
complete -c ldm -n '__ldm_is category' -l remove -d 'Delete it'
complete -c ldm -n '__ldm_is_bare login' -a '(__ldm_known logins)'
complete -c ldm -n '__ldm_is login' -s u -l user -x -d 'The name'
complete -c ldm -n '__ldm_is login' -l password-file -r -F -d 'Read the password from this file'
complete -c ldm -n '__ldm_is login' -l remove -d 'Delete the login'
complete -c ldm -n '__ldm_is_bare proxy' -a 'system none'
complete -c ldm -n '__ldm_is proxy' -l except -x -a 'local none' -d 'What is reached without the proxy'

complete -c ldm -n '__ldm_is_bare settings' -a 'download-dir sort-into-folders start-at-login max-concurrent connections max-retries keep-awake unpack delete-unpacked run-after speed-limit slow-mode slow-limit slow-hours download-hours video-quality video-format video-subtitles video-updates proxy no-proxy mirrors github-proxies upload-limit seed-ratio torrent-port torrent-upnp extra-trackers tracker-lists'
complete -c ldm -n '__ldm_setting_is download-dir' -a '(__fish_complete_directories)'
complete -c ldm -n '__ldm_setting_is sort-into-folders start-at-login keep-awake unpack delete-unpacked slow-mode slow-hours download-hours video-updates mirrors torrent-upnp extra-trackers' -a 'on off'
complete -c ldm -n '__ldm_setting_is speed-limit upload-limit' -a unlimited
complete -c ldm -n '__ldm_setting_is video-quality' -a 'best 2160 1440 1080 720 480 360'
complete -c ldm -n '__ldm_setting_is video-format' -a 'best compatible audio mp3'
complete -c ldm -n '__ldm_setting_is proxy' -a 'system none'
complete -c ldm -n '__ldm_setting_is no-proxy' -a 'local none'
complete -c ldm -n '__ldm_setting_is run-after video-subtitles' -a none
complete -c ldm -n '__ldm_setting_is github-proxies tracker-lists' -a 'none default'
complete -c ldm -n '__ldm_setting_is torrent-port' -a any
