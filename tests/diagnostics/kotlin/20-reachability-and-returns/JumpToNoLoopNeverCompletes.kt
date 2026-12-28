//! at: K19001@6:5 K19004@11:14
//! verdict: kotlinc 2.4.20 reject h=48a26938fb7f3de2 BREAK_OR_CONTINUE_OUTSIDE_A_LOOP@6:5 NOT_A_LOOP_LABEL@11:9 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@19:1
// A jump with no loop to go to is an error of its own, and the function does
// not complete through it.
fun outside(): Int {
    break
}

fun undefinedLabel(): Int {
    while (true) {
        break@absent
    }
}

fun labeled(): Int {
    present@ while (true) {
        break@present
    }
} //~ K20001 break-leaves-the-loop
