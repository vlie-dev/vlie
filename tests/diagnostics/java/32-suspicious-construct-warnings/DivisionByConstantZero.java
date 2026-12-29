//! tests: J32002 integral-division-by-constant-zero
//! xlint: divzero
//! verdict: javac 27.0.1.1 accept h=f76a8e3beda0c37e compiler.warn.div.zero@8:17 compiler.warn.div.zero@10:17 compiler.warn.div.zero@12:14 compiler.warn.div.zero@14:14 compiler.warn.div.zero@16:17 compiler.warn.div.zero@18:17
class Maths {
    static final int ZERO = 0;

    void run(int x, long y) {
        x = x / 0;
        //~^ J32002 integral-division-by-constant-zero
        x = x % 0;
        //~^ J32002 integral-division-by-constant-zero
        x /= 0;
        //~^ J32002 integral-division-by-constant-zero
        x %= ZERO;
        //~^ J32002 integral-division-by-constant-zero
        y = y / 0L;
        //~^ J32002 integral-division-by-constant-zero
        x = x / (1 - 1);
        //~^ J32002 integral-division-by-constant-zero
    }
}
