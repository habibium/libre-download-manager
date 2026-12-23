# Completion of ldm for fish.

function __ldm_ids
    command ldm complete ids 2>/dev/null
end

function __ldm_torrents
    __fish_complete_suffix .torrent
end

function __ldm_setting_is
    set -l words (commandline -opc)
    test (count $words) -eq 3; and test "$words[2]" = settings; and contains -- $words[3] $argv
end

function __ldm_needs_setting
    set -l words (commandline -opc)
    test (count $words) -eq 2; and test "$words[2]" = settings
end

complete -c ldm -f
complete -c ldm -n __fish_use_subcommand -s h -l help -d 'Show the help'
complete -c ldm -n __fish_use_subcommand -s V -l version -d 'Show the version'
complete -c ldm -n __fish_use_subcommand -a add -d 'Start downloading'
complete -c ldm -n __fish_use_subcommand -a list -d 'Show all downloads'
complete -c ldm -n __fish_use_subcommand -a tui -d 'Open the full screen'
complete -c ldm -n __fish_use_subcommand -a follow -d 'Show live progress'
complete -c ldm -n __fish_use_subcommand -a info -d 'Show speed, parts, sources and dates'
complete -c ldm -n __fish_use_subcommand -a pause -d Pause
complete -c ldm -n __fish_use_subcommand -a resume -d 'Continue, or retry a failed one'
complete -c ldm -n __fish_use_subcommand -a cancel -d 'Stop and delete the partial data'
complete -c ldm -n __fish_use_subcommand -a remove -d 'Drop from the list'
complete -c ldm -n __fish_use_subcommand -a priority -d 'Start earlier or later than others'
complete -c ldm -n __fish_use_subcommand -a limit -d 'Limit the speed of a download'
complete -c ldm -n __fish_use_subcommand -a files -d 'List or choose the files of a torrent'
complete -c ldm -n __fish_use_subcommand -a clear -d 'Drop finished downloads from the list'
complete -c ldm -n __fish_use_subcommand -a stats -d 'Show how much was downloaded'
complete -c ldm -n __fish_use_subcommand -a settings -d 'Show or change the settings'
complete -c ldm -n __fish_use_subcommand -a stop -d 'Stop the background engine'

complete -c ldm -n '__fish_seen_subcommand_from info follow pause resume cancel remove priority limit files' -k -a '(__ldm_ids)'
complete -c ldm -n '__fish_seen_subcommand_from pause resume cancel' -a all -d 'Every download'
complete -c ldm -n '__fish_seen_subcommand_from priority' -a 'high normal low' -d Priority
complete -c ldm -n '__fish_seen_subcommand_from limit' -a unlimited
complete -c ldm -n '__fish_seen_subcommand_from remove' -l delete-file -d 'Also delete the finished file'
complete -c ldm -n '__fish_seen_subcommand_from list info files stats settings add' -l json -d 'Print as JSON'
complete -c ldm -n '__fish_seen_subcommand_from files' -l select -x -a all -d 'Numbers such as 1,3-5 or all'
complete -c ldm -n '__fish_seen_subcommand_from stats' -l days -x -a '7 14 31' -d 'How many days'
complete -c ldm -n '__fish_seen_subcommand_from add tui files' -a '(__ldm_torrents)'

set -l add '__fish_seen_subcommand_from add'
complete -c ldm -n $add -s d -l dir -x -a '(__fish_complete_directories)' -d 'Where to save'
complete -c ldm -n $add -s o -l output -r -F -d 'File name'
complete -c ldm -n $add -s i -l from-file -r -F -d 'Add the links in this file'
complete -c ldm -n $add -s p -l priority -x -a 'high normal low' -d Priority
complete -c ldm -n $add -s c -l connections -x -d 'Connections for this download'
complete -c ldm -n $add -l limit -x -d 'Speed limit such as 500k'
complete -c ldm -n $add -l checksum -x -d 'Check the finished file'
complete -c ldm -n $add -l mirror -x -d 'Another address of the same file'
complete -c ldm -n $add -l files -x -d 'What to download from a torrent, such as 1,3-5'
complete -c ldm -n $add -l paused -d 'Add without starting'
complete -c ldm -n $add -s f -l follow -d 'Show progress until the downloads finish'
complete -c ldm -n $add -s H -l header -x -d 'Extra request header'
complete -c ldm -n $add -l cookie -x -d 'Cookies, or @file'
complete -c ldm -n $add -l referer -x -d 'Page that links to the file'
complete -c ldm -n $add -l user-agent -x -d 'Browser identification to send'
complete -c ldm -n $add -s h -l help -d 'Show the options'

complete -c ldm -n __ldm_needs_setting -a 'download-dir connections max-concurrent speed-limit max-retries mirrors github-proxies upload-limit seed-ratio torrent-port torrent-upnp'
complete -c ldm -n '__ldm_setting_is download-dir' -a '(__fish_complete_directories)'
complete -c ldm -n '__ldm_setting_is mirrors torrent-upnp' -a 'on off'
complete -c ldm -n '__ldm_setting_is speed-limit upload-limit' -a unlimited
complete -c ldm -n '__ldm_setting_is github-proxies' -a none
complete -c ldm -n '__ldm_setting_is torrent-port' -a any
