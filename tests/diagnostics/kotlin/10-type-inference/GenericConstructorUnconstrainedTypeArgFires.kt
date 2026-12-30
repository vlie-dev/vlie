//! verdict: kotlinc 2.4.20 reject h=47025217b2505212 CANNOT_INFER_PARAMETER_TYPE@5:13
class Box<T>

fun use() {
    val b = Box()
//          ^^^^^ K10003
}
