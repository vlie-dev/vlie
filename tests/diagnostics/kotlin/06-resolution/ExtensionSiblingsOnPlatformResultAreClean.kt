//! verdict: kotlinc 2.4.20 accept h=46791d852620beae
//! at: K46001@42:20
// ===== file: Model.java =====
public class Model {}
// ===== file: Holder.java =====
import java.util.List;

public class Holder {
    public final Model field = null;
    public Model model() { return null; }
    public Model getCurrent() { return null; }
    public List<Model> models() { return null; }
}
// ===== file: Use.kt =====
val Model.label: String get() = ""
var Model.tag: Int
    get() = 0
    set(value) {}
fun Model.describe(): String = ""
infix fun Model.pair(other: Model): Int = 0
operator fun Model.plus(n: Int): Model = this
operator fun Model.get(n: Int): Int = 0
operator fun Model.set(n: Int, value: Int) {}
operator fun Model.invoke(): Int = 0
operator fun Model.contains(n: Int): Boolean = true
operator fun Model.compareTo(other: Model): Int = 0
operator fun Model.iterator(): Iterator<Int> = TODO()
operator fun Model.component1(): Int = 0
operator fun Model.unaryMinus(): Int = 0
val <T : Model> T.self: T get() = this
fun <T : Model> T.same(): T = this

fun field(h: Holder): String = h.field.label //~ K46001
fun call(h: Holder): String = h.model().describe() //~ K46001
fun infixCall(h: Holder): Int = h.model() pair h.current //~ K46001
fun write(h: Holder) {
    h.model().tag = 1 //~ K46001
    h.current.tag += 1 //~ K46001
}
fun operators(h: Holder): Int {
    val sum = h.model() + 1
    h.model()[0] = h.current[1] //~ K46001
    h.model()[0] += 1 //~ K46001
    val called = h.model()() //~ K46001
    val inside = 1 in h.model()
    val less = h.model() < h.current
    for (n in h.model()) println(n) //~ K46001
    val (first) = h.model() //~ K46001
    return -h.model()
}
fun reference(h: Holder): () -> String = h.model()::describe
fun propertyReference(h: Holder): String = h.current::label.get()
fun generic(h: Holder): String = h.model().self.label //~ K46001
//~^ K46001
fun genericCall(h: Holder): String = h.current.same().describe() //~ K46001
//~^ K46001
fun element(h: Holder): String = h.models()[0].label //~ K46001
//~^ K46001
fun lambda(h: Holder): List<String> = h.models().map { it.describe() } //~ K46001
//~^ K46001
