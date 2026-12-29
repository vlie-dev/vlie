//! verdict: kotlinc 2.4.20 reject h=238d93dc0cf855f0 BREAK_OR_CONTINUE_OUTSIDE_A_LOOP@3:5
fun f() {
    break
//  ^^^^^ K19001 no-loop
}
