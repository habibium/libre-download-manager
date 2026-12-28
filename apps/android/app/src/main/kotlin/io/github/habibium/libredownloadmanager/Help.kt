package io.github.habibium.libredownloadmanager

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import io.github.habibium.libredownloadmanager.engine.Download
import io.github.habibium.libredownloadmanager.engine.Kind
import kotlinx.coroutines.flow.first

/** What the user can do about a failed download. */
enum class Step(@param:StringRes val label: Int, @param:DrawableRes val icon: Int) {
    Retry(R.string.retry, R.drawable.ic_refresh),
    StartOver(R.string.start_over, R.drawable.ic_refresh),
    ChooseFolder(R.string.choose_folder, R.drawable.ic_folder),
    FreeSpace(R.string.free_space_action, R.drawable.ic_storage),
    OpenLink(R.string.open_in_browser, R.drawable.ic_language),
    OpenWebsite(R.string.open_website, R.drawable.ic_language),
    AllowLocalNetwork(R.string.allow_access, R.drawable.ic_hub),
    GetNewLink(R.string.get_new_link, R.drawable.ic_language),
    EnterLink(R.string.enter_new_link, R.drawable.ic_link),
    AddLogin(R.string.add_login, R.drawable.ic_key),
    CheckProxy(R.string.proxy_settings, R.drawable.ic_lan),
    CheckPrograms(R.string.video_programs, R.drawable.ic_movie),
}

/** Why a download has failed, in the words of somebody who wants to help, and what to try, the best first. */
data class Help(@param:StringRes val text: Int, val steps: List<Step>) {
    constructor(@StringRes text: Int, vararg steps: Step) : this(text, steps.toList())

    companion object {
        /** [isAwaited] while the user looks for a new link in the browser. */
        fun of(download: Download, localNetworkBlocked: Boolean = false, isAwaited: Boolean = false): Help {
            val error = download.error.orEmpty()
            val known = of(error, localNetworkBlocked)
            val help = when {
                download.kind == Kind.MEDIA ->
                    if (known.text == R.string.help_unknown) Help(R.string.help_video, Step.Retry, Step.OpenLink) else known
                !download.needsNewLink -> known
                isAwaited -> Help(R.string.help_awaited, Step.EnterLink, Step.GetNewLink)
                // Nobody can tell from here which of the two helps.
                known.steps.first() == Step.AddLogin -> Help(known.text, known.steps + Step.EnterLink)
                download.page != null -> Help(R.string.help_expired, Step.GetNewLink, Step.EnterLink, Step.Retry)
                else -> Help(R.string.help_expired_elsewhere, Step.EnterLink, Step.OpenWebsite, Step.Retry)
            }
            val steps = help.steps.filter { step ->
                when (step) {
                    Step.OpenLink, Step.OpenWebsite -> Links.isWebLink(download.page ?: download.url)
                    Step.EnterLink -> download.kind == Kind.HTTP
                    Step.GetNewLink -> download.page?.let(Links::isWebLink) == true
                    else -> true
                }
            }
            return help.copy(steps = steps.ifEmpty { listOf(Step.Retry) })
        }

        /** [error] is the engine's own text. What is not known here still gets a way to go on. */
        fun of(error: String, localNetworkBlocked: Boolean = false): Help {
            fun says(vararg parts: String) = parts.any { error.contains(it, ignoreCase = true) }
            val status = Regex("answered (\\d{3})").find(error)?.groupValues?.get(1)?.toInt()
            return when {
                // Goes on with what a tracker has answered, so it comes first.
                error.startsWith("nobody") -> Help(R.string.help_nobody, Step.Retry)
                // The proxy may want a name and a password as well, or not reach a server.
                says("the proxy") || status == 407 -> Help(R.string.help_proxy, Step.CheckProxy, Step.Retry)
                says("only sent over a secure connection") -> Help(R.string.help_insecure, Step.EnterLink, Step.OpenLink)
                says("name or password", "name and a password") || status == 401 ->
                    Help(R.string.help_password, Step.AddLogin, Step.OpenLink, Step.Retry)
                says("yt-dlp", "programs for videos", "needs ffmpeg") -> Help(R.string.help_programs, Step.CheckPrograms, Step.Retry)
                says("no video") -> Help(R.string.help_no_video, Step.OpenLink, Step.Retry)
                says("not a robot") -> Help(R.string.wants_proof_text, Step.Retry, Step.OpenLink)
                says("logged in", "log in") -> Help(R.string.help_video_login, Step.OpenLink, Step.Retry)
                says("(DRM)", "password of its own", "some countries only", "not available any more", "is private") ->
                    Help(R.string.help_video_refused, Step.OpenLink, Step.Retry)
                says("not live right now", "has not started yet") -> Help(R.string.help_video_later, Step.Retry, Step.OpenLink)
                says("disk is full") -> Help(R.string.help_disk_full, Step.FreeSpace, Step.Retry)
                says("download folder", "cannot write") -> Help(R.string.help_folder, Step.ChooseFolder, Step.Retry)
                says("checksum") -> Help(R.string.help_checksum, Step.StartOver)
                says("different file", "keeps changing") -> Help(R.string.help_changed, Step.StartOver)
                says("web page instead") || status == 403 ->
                    Help(R.string.help_login, Step.OpenLink, Step.Retry)
                status == 404 || status == 410 -> Help(R.string.help_gone, Step.OpenWebsite, Step.Retry)
                status == 429 || status == 503 || status == 509 -> Help(R.string.help_busy, Step.Retry)
                status != null && status >= 500 -> Help(R.string.help_server, Step.Retry)
                says("torrent file is gone") -> Help(R.string.help_torrent_gone, Step.Retry)
                says("not at their place") -> Help(R.string.help_files_moved, Step.Retry)
                says("certificate") -> Help(R.string.help_certificate, Step.Retry, Step.OpenWebsite)
                says("redirect", "invalid url", "invalid host") -> Help(R.string.help_broken_link, Step.OpenWebsite)
                localNetworkBlocked -> Help(R.string.help_local_network, Step.AllowLocalNetwork, Step.Retry)
                says("connect", "find the server", "answer", "respon", "sending", "closed early") ->
                    Help(R.string.help_unreachable, Step.Retry)
                else -> Help(R.string.help_unknown, Step.Retry)
            }
        }

        /** Without the number that the system gives its errors. */
        fun plain(error: String) = error.replace(systemNumber, "")

        private val systemNumber = Regex(" \\(os error \\d+\\)")
    }
}
