# Completion of ldm for bash. Works without the bash-completion package, too.

_ldm() {
    local cur=${COMP_WORDS[COMP_CWORD]} prev=${COMP_WORDS[COMP_CWORD - 1]} command=${COMP_WORDS[1]}
    local words= kind= IFS=$' \t\n'
    COMPREPLY=()

    if ((COMP_CWORD == 1)); then
        words='add list tui follow info pause resume cancel remove priority limit files clear stats
            settings stop --help --version'
    else
        case $command:$prev in
            add:-d | add:--dir) kind=directory ;;
            add:-i | add:--from-file | add:-o | add:--output) kind=file ;;
            add:-p | add:--priority) words='high normal low' ;;
            add:-c | add:--connections | add:--limit | add:--checksum | add:--mirror | add:--files) ;;
            add:-H | add:--header | add:--cookie | add:--referer | add:--user-agent) ;;
            files:--select) words=all ;;
            stats:--days) words='7 14 31' ;;
            settings:download-dir) kind=directory ;;
            settings:mirrors | settings:torrent-upnp) words='on off' ;;
            settings:speed-limit | settings:upload-limit) words=unlimited ;;
            settings:github-proxies) words=none ;;
            settings:torrent-port) words=any ;;
            settings:settings)
                words='download-dir connections max-concurrent speed-limit max-retries mirrors
                    github-proxies upload-limit seed-ratio torrent-port torrent-upnp --json'
                ;;
            add:*)
                if [[ $cur == -* ]]; then
                    words='--dir --output --from-file --priority --connections --limit --checksum --mirror
                        --files --paused --follow --json --header --cookie --referer --user-agent --help'
                else
                    kind=torrent
                fi
                ;;
            tui:*) kind=torrent ;;
            list:*) words=--json ;;
            stats:*) words='--days --json' ;;
            info:*) words="$(ldm complete ids 2> /dev/null | cut -f 1) --json" ;;
            files:*)
                words="$(ldm complete ids 2> /dev/null | cut -f 1) --select --json"
                [[ -n $cur && $cur != -* && $cur != [0-9]* ]] && kind=torrent
                ;;
            limit:*)
                words=unlimited
                ((COMP_CWORD == 2)) && words=$(ldm complete ids 2> /dev/null | cut -f 1)
                ;;
            pause:* | resume:* | cancel:*) words="$(ldm complete ids 2> /dev/null | cut -f 1) all" ;;
            priority:*) words="$(ldm complete ids 2> /dev/null | cut -f 1) high normal low" ;;
            remove:*) words="$(ldm complete ids 2> /dev/null | cut -f 1) --delete-file" ;;
            follow:*) words=$(ldm complete ids 2> /dev/null | cut -f 1) ;;
        esac
    fi

    if [[ -n $kind ]]; then
        compopt -o filenames 2> /dev/null
        IFS=$'\n'
        case $kind in
            directory) COMPREPLY=($(compgen -d -- "$cur")) ;;
            file) COMPREPLY=($(compgen -f -- "$cur")) ;;
            torrent) COMPREPLY=($(compgen -d -- "$cur") $(compgen -f -X '!*.torrent' -- "$cur")) ;;
        esac
    else
        COMPREPLY=($(compgen -W "$words" -- "$cur"))
    fi
}

complete -F _ldm ldm
