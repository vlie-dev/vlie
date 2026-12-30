//! verdict: kotlinc 2.5.0 accept h=0282621a2de52fe3
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.io.InputStream
import java.io.OutputStream
import java.io.File
interface Editor {
    fun clear(): Editor
    fun putLong(key: String, value: Long): Editor
    fun apply()
}
interface Preferences { fun edit(): Editor }
inline fun Preferences.edit(block: Editor.() -> Unit) {
    val editor = edit()
    editor.block()
    editor.apply()
}
fun preferences(prefs: Preferences, id: Long) {
    prefs.edit { clear() }
    prefs.edit { putLong("id", id) }
}
fun country(value: String?) = value.equals("US", ignoreCase = true)
fun apk(file: File) = file.extension.equals("apk", ignoreCase = true)
fun convert(id: Int, latency: Double): Pair<Long, String> = id.toLong() to "${latency.toInt()}ms"
fun percentage(downloaded: Long, total: Long): Float? =
    if (total > 0) (downloaded.toFloat() / total).coerceIn(0f, 1f) else null
fun formatted(hour: Int, minute: Int) = "$hour:${minute.toString().padStart(2, '0')}"
fun flags(ids: Set<Int>, names: List<String>) = ids.isEmpty() && names.isNotEmpty()
data class App(val packageName: String)
fun sorted(apps: List<App>, selected: Set<String>) = apps.sortedWith(compareByDescending<App> { selected.contains(it.packageName) })
fun copy(input: InputStream, output: OutputStream): Long {
    var bytes = 0L
    val buffer = ByteArray(1024)
    var read: Int
    while (input.read(buffer).also { read = it } != -1) {
        output.write(buffer, 0, read)
        bytes += read
    }
    return bytes
}
