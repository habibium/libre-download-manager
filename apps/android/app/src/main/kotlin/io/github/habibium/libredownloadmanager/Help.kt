package io.github.habibium.libredownloadmanager

import androidx.annotation.StringRes

/** What the user can do about a failed download. */
enum class Step(@param:StringRes val label: Int) {
    Retry(R.string.retry),
    StartOver(R.string.start_over),
    FreeSpace(R.string.free_space_action),
    OpenLink(R.string.open_in_browser),
    OpenWebsite(R.string.open_website),
    AllowLocalNetwork(R.string.allow_access),
}

/** Why a download has failed, in the words of somebody who wants to help, and what to try, the best first. */
data class Help(@param:StringRes val text: Int, val steps: List<Step>) {
    constructor(@StringRes text: Int, vararg steps: Step) : this(text, steps.toList())

    companion object {
        /** [error] is the engine's own text. What is not known here still gets a way to go on. */
        fun of(error: String, localNetworkBlocked: Boolean = false): Help {
            fun says(vararg parts: String) = parts.any { error.contains(it, ignoreCase = true) }
            val status = Regex("answered (\\d{3})").find(error)?.groupValues?.get(1)?.toInt()
            return when {
                says("disk is full") -> Help(R.string.help_disk_full, Step.FreeSpace, Step.Retry)
                says("download folder", "cannot write") -> Help(R.string.help_folder, Step.Retry)
                says("checksum") -> Help(R.string.help_checksum, Step.StartOver)
                says("different file", "keeps changing") -> Help(R.string.help_changed, Step.StartOver)
                says("web page instead") || status == 401 || status == 403 ->
                    Help(R.string.help_login, Step.OpenLink, Step.Retry)
                status == 404 || status == 410 -> Help(R.string.help_gone, Step.OpenWebsite, Step.Retry)
                status == 429 || status == 503 || status == 509 -> Help(R.string.help_busy, Step.Retry)
                status != null && status >= 500 -> Help(R.string.help_server, Step.Retry)
                says("certificate") -> Help(R.string.help_certificate, Step.Retry, Step.OpenWebsite)
                says("redirect", "invalid url", "invalid host") -> Help(R.string.help_broken_link, Step.OpenWebsite)
                localNetworkBlocked -> Help(R.string.help_local_network, Step.AllowLocalNetwork, Step.Retry)
                says("connect", "find the server", "answer", "respon", "sending", "closed early") ->
                    Help(R.string.help_unreachable, Step.Retry)
                else -> Help(R.string.help_unknown, Step.Retry)
            }
        }
    }
}
