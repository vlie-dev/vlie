//! verdict: kotlinc 2.4.20 reject h=b6e759119bfbb20c VAL_OR_VAR_ON_LOOP_PARAMETER@3:10
fun f(xs: List<Int>): Int {
    for (val x in xs) {}
      // ^^^ K02007 continues-after-val-var
    return xs.size
}
