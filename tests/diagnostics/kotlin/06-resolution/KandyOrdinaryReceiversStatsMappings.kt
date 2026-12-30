//! verdict: kotlinc 2.5.0 accept h=b70e4dbfb8fa3bdc
//! language-version: 2.4
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import kotlin.reflect.KProperty

interface ColumnReference<out T>
interface DataColumn<out T> : ColumnReference<T>
interface ColumnAccessor<out T> : ColumnReference<T>
interface Mapping<T>
class Parameters<T> { fun expand(from: Double, to: Double) {} }
class Setter { fun <T> constant(value: T) {} }
interface WithX {
    fun <T> x(column: ColumnReference<T>, parameters: Parameters<T>.() -> Unit = {}): Mapping<T> = TODO()
    fun <T> x(column: KProperty<T>, parameters: Parameters<T>.() -> Unit = {}): Mapping<T> = TODO()
    fun <T> x(column: DataColumn<T>, parameters: Parameters<T>.() -> Unit = {}): Mapping<T> = TODO()
    fun <T> x(values: Iterable<T>, name: String? = null, parameters: Parameters<T>.() -> Unit = {}): Mapping<T> = TODO()
    fun x(column: String, parameters: Parameters<Any?>.() -> Unit = {}): Mapping<Any?> = TODO()
}
interface WithY {
    val y: Setter get() = Setter()
    fun <T> y(column: ColumnReference<T>): Mapping<T> = TODO()
    fun <T> y(values: DataColumn<T>): Mapping<T> = TODO()
}
interface WithRange {
    fun <T> yMin(column: ColumnReference<T>): Mapping<T> = TODO()
    fun <T> yMax(column: ColumnReference<T>): Mapping<T> = TODO()
}
class Layer : WithX, WithY, WithRange {
    fun <T> fillColor(column: ColumnReference<T>) {}
    fun <T> explode(column: ColumnReference<T>) {}
    fun tooltips(vararg columns: ColumnReference<*>) {}
    fun tooltips(vararg columns: String) {}
}
class Stat<X, Y>(val x: DataColumn<X>, val y: DataColumn<Y>, val count: DataColumn<Int>)
class PlotBuilder {
    fun points(block: Layer.() -> Unit) {}
    fun area(block: Layer.() -> Unit) {}
    fun pie(block: Layer.() -> Unit) {}
}
class Statistics<X, Y>(val Stat: Stat<X, Y>) : LayerScope()
open class LayerScope {
    fun points(block: Layer.() -> Unit) {}
    fun pie(block: Layer.() -> Unit) {}
}
fun <X, Y> PlotBuilder.statistics(x: ColumnAccessor<X>, y: ColumnAccessor<Y>, block: Statistics<X,Y>.() -> Unit) {}
fun <T> PlotBuilder.densityPlot(column: ColumnAccessor<T>, adjust: Double = 1.0, block: Statistics<Double,Double>.() -> Unit = {}) {}
fun <T> PlotBuilder.histogram(column: ColumnAccessor<T>, bins: Int, block: Statistics<Double,Int>.() -> Unit = {}) {}
infix fun <T> DataColumn<T>.named(name: String): DataColumn<T> = this
class Layout { var title: String? = null; fun style(block: Layout.() -> Unit) {} }
val PlotBuilder.layout: Layout get() = Layout()
fun PlotBuilder.layout(block: Layout.() -> Unit) {}
fun mappings(plot: PlotBuilder, a: ColumnAccessor<String>, b: ColumnAccessor<Double>) {
    plot.apply {
        statistics(a, b) { points { x(Stat.x) { expand(0.0, 0.5) }; y(Stat.y) }; pie { fillColor(Stat.x named "category") } }
        densityPlot(b, adjust = 0.8) { points { x(Stat.x) } }
        histogram(b, bins = 12) { points { x(Stat.x) } }
        points { x(a); y(b); tooltips(a, b); yMin(b); yMax(b) }
        pie { explode(b) }
        area { y.constant(5.0) }
        layout.title = "histogram"
        layout.style { }
        layout { title = "plot" }
    }
}
