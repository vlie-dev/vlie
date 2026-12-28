//! verdict: kotlinc 2.4.20 reject h=70af68aa8d65b001 WRONG_NUMBER_OF_TYPE_ARGUMENTS@4:18
import java.awt.List

fun f(items: List<String>) {}
//               ^^^^^^^^ K09002
