package io.github.habibium.libredownloadmanager

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import io.github.habibium.libredownloadmanager.engine.Download

/** What the user can do about a failed download. */
enum class Step(@param:StringRes val label: Int, @param:DrawableRes val icon: Int) {
    Retry(R.string.retry, R.drawable.ic_refresh),
    StartOver(R.string.start_over, R.drawable.ic_refresh),
    ChooseFolder(R.string.choose_folder, R.drawable.ic_folder),
    FreeSpace(R.string.free_space_action, R.drawable.ic_storage),
    OpenLink(R.string.open_in_browser, R.drawable.ic_language),
    OpenWebsite(R.string.open_website, R.drawable.ic_language),
    AllowLocalNetwork(R.string.allow_access, R.drawable.ic_hub),
}

/** Why a download has failed, in the words of somebody who wants to help, and what to try, the best first. */
data class Help(@param:StringRes val text: Int, val steps: List<Step>) {
    constructor(@StringRes text: Int, vararg steps: Step) : this(text, steps.toList())

    companion object {
        /** Another folder needs a link to start from again, which a torrent file does not have. */
        fun of(download: Download, localNetworkBlocked: Boolean = false): Help = of(download.error.orEmpty(), localNetworkBlocked)
            .run { if (download.url.isEmpty()) copy(steps = steps - setOf(Step.ChooseFolder, Step.OpenLink, Step.OpenWebsite)) else this }
            .run { if (steps.isEmpty()) copy(steps = listOf(Step.Retry)) else this }

        /** [error] is the engine's own text. What is not known here still gets a way to go on. */
        fun of(error: String, localNetworkBlocked: Boolean = false): Help {
            fun says(vararg parts: String) = parts.any { error.contains(it, ignoreCase = true) }
            val status = Regex("answered (\\d{3})").find(error)?.groupValues?.get(1)?.toInt()
            return when {
                // Goes on with what a tracker has answered, so it comes first.
                error.startsWith("nobody") -> Help(R.string.help_nobody, Step.Retry)
                says("disk is full") -> Help(R.string.help_disk_full, Step.FreeSpace, Step.Retry)
                says("download folder", "cannot write") -> Help(R.string.help_folder, Step.ChooseFolder, Step.Retry)
                says("checksum") -> Help(R.string.help_checksum, Step.StartOver)
                says("different file", "keeps changing") -> Help(R.string.help_changed, Step.StartOver)
                says("web page instead") || status == 401 || status == 403 ->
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
