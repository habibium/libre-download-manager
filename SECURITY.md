# Security

## Report a problem

Please report it privately, not as an issue: open **Security and quality** at the top of this repository and click
[**Report a vulnerability**](https://github.com/habibium/libre-download-manager/security/advisories/new). Only you and
the maintainers can read it. If that button is missing, open an issue that only asks for a way to reach us, without
any details.

It helps to know:

- the version and the system
- what somebody has to do to use the problem, with a file, page or command if you have one
- what they gain from it

Leave out real cookies, passwords and private addresses. You will get an answer, and once a fix is released, credit
in its notes if you want it.

## Versions

Fixes go into the newest release only. There are no older versions that are kept up to date.

## What counts

The engine reads what strangers send and holds the logins of your browser, so these matter most:

- a file that ends up outside of its folder, or replaces another one without asking
- cookies or passwords in a log, in the list of downloads or in the hands of another user of the computer
- a web page that makes the extension or the engine do something that nobody clicked
- a server, torrent or archive that makes the program run code, crash or fill the disk

[docs/architecture.md](docs/architecture.md) describes what protects against that. Programs of your own user account can
control the engine. That is intended: they could read your files anyway.

Problems in yt-dlp, FFmpeg or a library belong to those projects. Tell us too if this program makes them worse or
brings an old version along.
