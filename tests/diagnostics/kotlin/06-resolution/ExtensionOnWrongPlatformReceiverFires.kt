//! verdict: kotlinc 2.4.20 reject h=86fd46e2f8b848a2 UNRESOLVED_REFERENCE_WRONG_RECEIVER@16:48 UNRESOLVED_REFERENCE_WRONG_RECEIVER@18:48 UNRESOLVED_REFERENCE_WRONG_RECEIVER@20:46 UNSAFE_CALL@23:17 UNSAFE_CALL@27:17
// ===== file: Model.java =====
public class Model {}
// ===== file: Other.java =====
public class Other {}
// ===== file: Holder.java =====
public class Holder {
    public Model model() { return null; }
    public Other other() { return null; }
    public Other getCurrent() { return null; }
}
// ===== file: Use.kt =====
val Model.label: String get() = ""
fun Model.describe(): String = ""

fun wrongMethod(h: Holder): String = h.other().label //~ K06011
//~^ K46001
fun wrongGetter(h: Holder): String = h.current.label //~ K06011
//~^ K46001
fun wrongCall(h: Holder): String = h.other().describe() //~ K06011
fun nullableProperty(h: Holder): String {
    val model: Model? = h.model()
    return model.label //~ K12004
}
fun nullableCall(h: Holder): String {
    val model: Model? = h.model()
    return model.describe() //~ K12004
}
