//! tests: K11004 java-override-of-kotlin-function
//! verdict: kotlinc 2.5.0 reject h=2ed9b014ce7686a6 NO_VALUE_FOR_PARAMETER@26:9 NAMED_PARAMETER_NOT_FOUND@26:15 NO_VALUE_FOR_PARAMETER@29:10 NAMED_ARGUMENTS_NOT_ALLOWED@29:25 NAMED_PARAMETER_NOT_FOUND@29:25 NAME_FOR_AMBIGUOUS_PARAMETER@32:17
// ===== file: Shape.kt =====
package a
interface Shape {
    fun scale(factor: Int, origin: String)
}
interface Resized {
    fun scale(by: Int, origin: String)
}
// ===== file: Box.java =====
package a;
public class Box implements Shape {
    @Override public void scale(int own, String at) {}
}
// ===== file: Mixed.java =====
package a;
public class Mixed implements Shape, Resized {
    @Override public void scale(int own, String at) {}
}
// ===== file: main.kt =====
package a
fun use(box: Box, mixed: Mixed, list: ArrayList<String>) {
    box.scale(factor = 1, origin = "")
    box.scale(origin = "", factor = 1)
    box.scale(own = 1, origin = "")
    //              ^ K11004
    list.add(index = 0, element = "")
    list.ensureCapacity(minCapacity = 1)
    //                                ^ K11006
    mixed.scale(1, origin = "")
    mixed.scale(factor = 1, origin = "")
    //                   ^ K11004
}
