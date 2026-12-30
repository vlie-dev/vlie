//! verdict: kotlinc 2.4.20 reject h=9782952f2b55bcc3 VAL_OR_VAR_ON_LOOP_PARAMETER@3:10 VAL_OR_VAR_ON_LOOP_PARAMETER@5:10
fun f(xs: List<Int>) {
    for (val x in xs) {}
      // ^^^ K02007 val-or-var-on-loop-var
    for (var y in xs) {}
      // ^^^ K02007 val-or-var-on-loop-var
}
