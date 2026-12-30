//! tests: K06015 component-n
//! verdict: kotlinc 2.5.0 reject h=ad86d0d7ea192647 COMPONENT_FUNCTION_AMBIGUITY@13:18 COMPONENT_FUNCTION_AMBIGUITY@13:18
interface Left
interface Right
interface Both : Left, Right

operator fun Left.component1(): Int = 1
operator fun Left.component2(): Int = 2
operator fun Right.component1(): String = "1"
operator fun Right.component2(): String = "2"

fun use(x: Both) {
    val (a, b) = x
              // ^ K06015
              // ^ K06015
}
