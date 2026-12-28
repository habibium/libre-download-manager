# Completion of ldm for bash. Works without the bash-completion package, too.

_ldm_known() {
    ldm complete "$1" 2> /dev/null | cut -f 1
}

# Offers the words that begin with what was typed. Neither they nor the names of files are ever expanded: strangers name
# servers and files, and `$(…)` in a name must not run, now or when the line is entered.
_ldm_offer() {
    local typed=$1 word quoted
    local -a offered
    IFS=$' \t\n' read -r -d '' -a offered <<< "$2"
    for word in "${offered[@]}"; do
        printf -v quoted %q "$word"
        [[ $word == "$typed"* || $quoted == "$typed"* ]] && COMPREPLY+=("$quoted")
    done
}

_ldm_files() {
    local name
    while IFS= read -r name; do COMPREPLY+=("$name"); done < <(compgen "$@")
}

_ldm() {
    local cur=${COMP_WORDS[COMP_CWORD]} prev=${COMP_WORDS[COMP_CWORD - 1]} command=${COMP_WORDS[1]}
    local words= kind=
    local place='--dir --folder --category --priority --limit --at --now --paused --again --follow --json'
    COMPREPLY=()

    if ((COMP_CWORD == 1)); then
        words='add video links list tui follow info stats pause resume cancel remove clear rename move renew
            unpack files start queue priority limit slow when-done settings category login proxy video-tools
            stop --help --version'
    else
        case $command:$prev in
            add:-d | video:-d | links:-d | *:--dir) kind=directory ;;
            category:--folder) kind=directory ;;
            add:-i | add:-o | video:-o | *:--from-file | *:--output | *:--cookies | *:--password-file) kind=file ;;
            add:-p | video:-p | links:-p | *:--priority) words='high normal low' ;;
            *:--category) words=$(_ldm_known categories) ;;
            links:-t | links:--type) words="$(_ldm_known categories) torrent file page all" ;;
            video:-q | video:--quality) words='best 2160 1440 1080 720 480 360' ;;
            *:--subs) words=none ;;
            *:--except) words='local none' ;;
            *:--at) words='02:00 tomorrow +1h' ;;
            add:-c | add:-H | links:-m | login:-u) ;;
            *:--connections | *:--limit | *:--checksum | *:--mirror | *:--files | *:--folder | *:--items) ;;
            *:--header | *:--cookie | *:--referer | *:--user-agent | *:--match | *:--name | *:--types | *:--user) ;;
            files:--select) words=all ;;
            stats:--days) words='7 14 31' ;;
            settings:download-dir) kind=directory ;;
            settings:sort-into-folders | settings:start-at-login | settings:keep-awake | settings:unpack | \
                settings:delete-unpacked | settings:slow-mode | settings:video-updates | settings:mirrors | \
                settings:torrent-upnp | settings:extra-trackers) words='on off' ;;
            settings:speed-limit | settings:upload-limit) words=unlimited ;;
            settings:slow-hours | settings:download-hours) words='on off' ;;
            settings:video-quality) words='best 2160 1440 1080 720 480 360' ;;
            settings:video-format) words='best compatible audio mp3' ;;
            settings:proxy) words='system none' ;;
            settings:no-proxy) words='local none' ;;
            settings:run-after | settings:video-subtitles) words=none ;;
            settings:github-proxies | settings:tracker-lists) words='none default' ;;
            settings:torrent-port) words=any ;;
            settings:settings)
                words='download-dir sort-into-folders start-at-login max-concurrent connections max-retries
                    keep-awake unpack delete-unpacked run-after speed-limit slow-mode slow-limit slow-hours
                    download-hours video-quality video-format video-subtitles video-updates proxy no-proxy
                    mirrors github-proxies upload-limit seed-ratio torrent-port torrent-upnp extra-trackers
                    tracker-lists --json --help'
                ;;
            add:*)
                if [[ $cur == -* ]]; then
                    words="$place --output --from-file --literal --unpack --no-unpack --connections --checksum
                        --mirror --files --header --cookie --referer --user-agent --help"
                else
                    kind=torrent
                fi
                ;;
            video:*)
                words="$place --quality --compatible --audio --mp3 --subs --list --items --cookies --output --help"
                ;;
            links:*) words="$place --add --type --match --items --cookies --unpack --no-unpack --help" ;;
            tui:*) kind=torrent ;;
            list:*) words=--json ;;
            stats:*) words='--days --json' ;;
            info:*) words="$(_ldm_known ids) --json" ;;
            files:*)
                words="$(_ldm_known ids) --select --json"
                [[ -n $cur && $cur != -* && $cur != [0-9]* ]] && kind=torrent
                ;;
            limit:*)
                words=unlimited
                ((COMP_CWORD == 2)) && words=$(_ldm_known ids)
                ;;
            queue:*)
                words='first up down last'
                ((COMP_CWORD == 2)) && words=$(_ldm_known ids)
                ;;
            move:*)
                if ((COMP_CWORD == 2)) || [[ $cur == [0-9]* ]]; then words=$(_ldm_known ids); else kind=directory; fi
                ;;
            rename:* | renew:*)
                ((COMP_CWORD == 2)) && words=$(_ldm_known ids)
                [[ $command == renew && $cur == -* ]] &&
                    words='--from-browser --header --cookie --referer --user-agent --help'
                ;;
            start:*) words="$(_ldm_known ids) --at --now" ;;
            slow:*) words='on off --json' ;;
            when-done:*) words='sleep shut-down nothing --json' ;;
            category:category) words="$(_ldm_known categories) --json" ;;
            category:*) words='--types --folder --name --remove' ;;
            login:login) words="$(_ldm_known logins) --json" ;;
            login:*) words='--user --password-file --remove' ;;
            proxy:*) words='system none --except --json' ;;
            video-tools:*) words='install remove --json' ;;
            pause:* | resume:* | cancel:*) words="$(_ldm_known ids) all" ;;
            priority:*) words="$(_ldm_known ids) high normal low" ;;
            remove:*) words="$(_ldm_known ids) --delete-file" ;;
            follow:* | unpack:*) words=$(_ldm_known ids) ;;
        esac
    fi

    if [[ -n $kind ]]; then
        # Bash quotes these itself.
        compopt -o filenames 2> /dev/null
        case $kind in
            directory) _ldm_files -d -- "$cur" ;;
            file) _ldm_files -f -- "$cur" ;;
            torrent) _ldm_files -d -- "$cur"; _ldm_files -f -X '!*.torrent' -- "$cur" ;;
        esac
    else
        _ldm_offer "$cur" "$words"
    fi
}

complete -F _ldm ldm
