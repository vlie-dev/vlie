//! verdict: kotlinc 2.4.20 accept h=1992293c75980bc1
//! tests: K04002 public-binary-import
//! expect: none
import java.lang.Integer.MAX_VALUE

fun limit(): Int = MAX_VALUE
