package io.github.habibium.libredownloadmanager

object Checksum {
    private val lengths = mapOf("md5" to 32, "sha1" to 40, "sha256" to 64, "sha512" to 128)

    /**
     * The form the engine expects, such as `sha256:9f86…`, or null if this is no checksum. Websites print the
     * bare hash, or `<hash>  <file name>`, and the length tells which kind it is.
     */
    fun parse(text: String): String? {
        val words = text.trim().lowercase().split(Regex("[\\s=()]+")).filter(String::isNotEmpty)
        val named = words.firstNotNullOfOrNull { word ->
            val kind = word.substringBefore(':').replace("-", "")
            val hash = word.substringAfter(':', "")
            "$kind:$hash".takeIf { lengths[kind] == hash.length && isHex(hash) }
        }
        return named ?: words.firstNotNullOfOrNull { word ->
            lengths.entries.find { it.value == word.length && isHex(word) }?.let { "${it.key}:$word" }
        }
    }

    private fun isHex(text: String) = text.all { it in '0'..'9' || it in 'a'..'f' }
}
