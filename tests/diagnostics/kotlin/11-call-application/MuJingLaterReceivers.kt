//! verdict: kotlinc 2.5.0 accept h=d3a2a38b132fb0e9
//! language-version: 2.2
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package probe
import java.io.File
import kotlin.reflect.KProperty

class State<T>(var value: T)
operator fun <T> State<T>.getValue(owner: Any?, property: KProperty<*>): T = value
operator fun <T> State<T>.setValue(owner: Any?, property: KProperty<*>, next: T) { value = next }
fun <T> remember(computation: () -> T): T = computation()
fun <T> remember(key: Any?, computation: () -> T): T = computation()
fun <T> mutableStateOf(value: T): State<T> = State(value)
class TextFieldValue(val text: String)
object Modifier
fun CustomTextField(value: TextFieldValue, onValueChange: (TextFieldValue) -> Unit, modifier: Modifier) {}
fun CustomTextField(value: String, onValueChange: (String) -> Unit, modifier: Modifier) {}
fun controls() {
    var queueText by remember { mutableStateOf("3") }
    var gpuDeviceText by remember { mutableStateOf("0") }
    CustomTextField(value = queueText, onValueChange = { new -> queueText = new.filter { it.isDigit() } }, modifier = Modifier)
    CustomTextField(value = gpuDeviceText, onValueChange = { new -> gpuDeviceText = new.filter { it.isDigit() } }, modifier = Modifier)
}
class CoroutineScope
class LazyListState
interface LazyListItemInfo { val index: Int }
class ReorderableLazyListState
fun rememberReorderableLazyListState(state: LazyListState, padding: Int = 0, onMove: suspend CoroutineScope.(LazyListItemInfo, LazyListItemInfo) -> Unit): ReorderableLazyListState = TODO()
fun reorder(selectedFileList: List<File>, updateOrder: (List<File>) -> Unit, listState: LazyListState) {
    val viewList = selectedFileList.map { it }
    var items by remember(viewList) { mutableStateOf(viewList) }
    rememberReorderableLazyListState(listState) { from, to ->
        items = items.toMutableList().apply { add(to.index, removeAt(from.index)) }
        updateOrder(items)
    }
}
fun input(line: String, initial: String): List<Pair<Char, Boolean>> {
    var remainWords by remember { mutableStateOf(initial) }
    val typingResult = remember { mutableListOf<Pair<Char, Boolean>>() }
    if (remainWords.isNotEmpty()) {
        if (remainWords.length >= line.length) remainWords = remainWords.substring(0, line.length)
        val inputChars = remainWords.toMutableList()
        for (i in inputChars.indices) {
            val inputChar = inputChars[i]
            val char = line[i]
            if (inputChar == char) typingResult.add(Pair(inputChar, true))
        }
        remainWords = ""
    }
    return typingResult
}
