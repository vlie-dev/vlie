//! tests: J08012 compound-assignment-narrows
//! xlint: lossy-conversions
//! verdict: javac 27.0.1.1 accept h=6af5946e221c8c07 compiler.warn.possible.loss.of.precision@6:14 compiler.warn.possible.loss.of.precision@8:14 compiler.warn.possible.loss.of.precision@10:14 compiler.warn.possible.loss.of.precision@12:14
class Sums {
    void run(byte b, int k, float f) {
        b += 1L;
        //~^ J08012 compound-assignment-narrows
        k += 1.5;
        //~^ J08012 compound-assignment-narrows
        k -= 2L;
        //~^ J08012 compound-assignment-narrows
        f += 1.0;
        //~^ J08012 compound-assignment-narrows
    }
}
