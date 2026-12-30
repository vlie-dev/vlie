//! tests: J32002 integral-division-by-constant-zero
//! varies: boxed integral compound assignment
//! xlint: divzero
//! verdict: javac 27.0.1.1 accept h=ce4174140101643a compiler.warn.div.zero@7:14 compiler.warn.div.zero@9:14
class Maths {
    void run(Integer x, Double d) {
        x /= 0;
        //~^ J32002 integral-division-by-constant-zero
        x %= 0;
        //~^ J32002 integral-division-by-constant-zero
        d /= 0;
    }
}
