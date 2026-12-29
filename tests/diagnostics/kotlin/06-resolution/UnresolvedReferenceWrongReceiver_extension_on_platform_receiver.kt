//! tests: K06011 extension-on-platform-receiver
//! verdict: kotlinc 2.4.20 accept h=fbfb7a518ccedc7a
// ===== file: Holder.java =====
import java.util.List;

public class Holder {
    public Model model() { return null; }
    public Model getCurrent() { return null; }
    public Model[] all() { return null; }
    public List<String> names() { return null; }
    public StringBuilder text() { return null; }
}
// ===== file: Model.java =====
public class Model {}
// ===== file: Lazy.java =====
public class Lazy {
    public Model value() { return null; }
}
// ===== file: Use.kt =====
import kotlin.reflect.KProperty

val Model.label: String get() = ""
val Array<out Model>.first: Int get() = 0
val List<String>.total: Int get() = size
val StringBuilder.marker: Int get() = length
operator fun Model.getValue(owner: Any?, property: KProperty<*>): Int = 0

fun byMethod(h: Holder): String = h.model().label //~ K46001
fun byGetter(h: Holder): String = h.current.label //~ K46001
fun array(h: Holder): Int = h.all().first //~ K46001
fun list(h: Holder): Int = h.names().total //~ K46001
fun builder(h: Holder): Int = h.text().marker //~ K46001
fun chained(h: Holder): Int = h.text().append("x").marker //~ K46001
//~^ K46001
fun implicit(h: Holder): String = with(h.model()) { label }
fun delegated(l: Lazy): Int {
    val x: Int by l.value()
    return x
}
