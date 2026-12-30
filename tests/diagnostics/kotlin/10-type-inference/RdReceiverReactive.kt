//! verdict: kotlinc 2.5.0 accept h=1bd6116ed7a0b0a9 UNNECESSARY_NOT_NULL_ASSERTION@53:30
//! at: K46001@27:19 K46001@34:60 K46001@35:16
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package probe.rd
import kotlin.math.max
import javax.swing.*
import javax.swing.event.ListSelectionListener
class Lifetime { companion object { val Eternal = Lifetime() } }
interface IOptPropertyView<T : Any>
class OptProperty<T : Any>(initial: T? = null) : IOptPropertyView<T> { val valueOrThrow: T = initial ?: error(""); fun set(value: T) {} }
fun <TSource : Any, TResult : Any> List<IOptPropertyView<TSource>>.foldRightOpt(lifetime: Lifetime, initial: TResult, func: (TSource, TResult) -> TResult): OptProperty<TResult> = OptProperty(initial)
fun <TSource : Any, TResult : Any> Iterable<IOptPropertyView<TSource>>.foldOpt(lifetime: Lifetime, initial: TResult, func: (TResult, TSource) -> TResult): OptProperty<TResult> = OptProperty(initial)
fun fold() {
    val xs = arrayListOf<Int>(0, 0, 0, 0).map { OptProperty(it) }
    val x = xs.foldOpt(Lifetime.Eternal, Int.MIN_VALUE) { acc, x -> max(acc, x) }
    val strings = arrayListOf<Int>(1,2,3).map { OptProperty(it.toString()) }
    val y = strings.foldOpt(Lifetime.Eternal, "start") { acc, x -> acc + " " + x }
    val z = strings.foldRightOpt(Lifetime.Eternal, "end") { x, acc -> x + " " + acc }
}
interface IPropertyView<T>
fun <T> proxyProperty(initial: T, register: (Lifetime, (T) -> Unit) -> Unit): IPropertyView<T> = error("")
fun <T,R> IPropertyView<T>.map(f: (T) -> R): IPropertyView<R> = error("")
fun ListSelectionModel.selectedIndexes(): IPropertyView<List<Int>> = proxyProperty(listOf()) { lifetime, set ->
    val listener = ListSelectionListener {
        val lsm = it.source as ListSelectionModel
        val list = ArrayList<Int>()
        for (i in lsm.minSelectionIndex..lsm.maxSelectionIndex) if (lsm.isSelectedIndex(i)) list.add(i)
        set(list)
    }
    addListSelectionListener(listener)
}
fun <E> JList<E>.selectedItems(): IPropertyView<List<E>> = this@selectedItems.selectionModel.selectedIndexes().map { list ->
    list.map { this@selectedItems.model.getElementAt(it) }
}
class Late {
    lateinit var contextsInternal: String
    lateinit var realScheduler: String
    fun use() {
        require(!this::contextsInternal.isInitialized) { "can't replace" }
        require(!::realScheduler.isInitialized)
    }
}
fun nestedFold(namespace: String, body: () -> Unit): () -> Unit = namespace.split("::").foldRight(body) { s, acc -> { println(s); acc() } }

class OptionalProperty<T>(val value: T)
fun schedule(action: () -> Unit) { action() }
fun captured() {
    var property: OptionalProperty<Int>? = null
    schedule { property = OptionalProperty(123) }
    checkNotNull(property)
    val value: Int = property!!.value
}
class Model
class Root<T> { fun set(value: T) {} }
class Interning<T>(val root: Root<T>)
class Holder
val Holder.interningExt: Interning<Model> get() = Interning(Root())
fun generatedRoot(server: Holder, model: Model) {
    server.interningExt.root.set(model)
}
enum class AddRemove { Add, Remove }
class ObservableSet<T> { fun advise(handler: (AddRemove,T) -> Unit) {} }
fun advise(set: ObservableSet<Int>) {
    val events = mutableListOf<Int>()
    set.advise { kind, value -> events.add(if (kind == AddRemove.Add) value else -value) }
}
