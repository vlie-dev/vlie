//! verdict: kotlinc 2.4.20 reject h=df3ab935cae624ae PROPERTY_WITH_BACKING_FIELD_INSIDE_VALUE_CLASS@7:5 DELEGATED_PROPERTY_INSIDE_VALUE_CLASS@9:19
class Cell {
    operator fun getValue(thisRef: Any?, property: Any?): Int = 0
}

inline class P(val x: Int) {
    val y = 1
     // ^ K14024
    val z: Int by Cell()
     // ^ K14037
}
