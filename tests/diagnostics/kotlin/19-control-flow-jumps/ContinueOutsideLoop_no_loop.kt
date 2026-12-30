//! verdict: kotlinc 2.4.20 reject h=099731c50b366113 BREAK_OR_CONTINUE_OUTSIDE_A_LOOP@3:5
fun f() {
    continue
//  ^^^^^^^^ K19002 no-loop
}
