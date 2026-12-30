//! tests: J50001 static-import-unused
//! verdict: javac 27.0.1.1 accept h=b46417d9e6654641
// A single-static import whose member nothing in the file names.
import static java.lang.Math.max;
//~^ J50001

class Checks {
    int pick(int a, int b) {
        return a > b ? a : b;
    }
}
