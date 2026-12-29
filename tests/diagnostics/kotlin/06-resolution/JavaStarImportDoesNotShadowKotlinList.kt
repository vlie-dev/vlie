//! verdict: kotlinc 2.4.20 reject h=f647dfbc1cdad4c7 WRONG_NUMBER_OF_TYPE_ARGUMENTS@9:21
import java.awt.*

fun f(items: List<String>): Boolean {
    for (item in items) {}
    return items.isNotEmpty()
}

fun g(button: Button<String>) {}
//                  ^^^^^^^^ K09002
