//! tests: J30003 import-selects-proprietary-class
//! verdict: javac 27.0.1.1 accept h=fb925f51465db7ca compiler.warn.sun.proprietary@5:16 compiler.warn.sun.proprietary@7:23 compiler.warn.sun.proprietary@11:5
// An import names the class it selects, and javac checks it as any other
// use: a single-type import's type and a static import's class.
import sun.misc.Unsafe;
//             ^^^^^^^ J30003 import-selects-proprietary-class
import static sun.misc.Unsafe.getUnsafe;
//                    ^^^^^^^ J30003 import-selects-proprietary-class

class Memory {
    Unsafe unsafe() {
//  ^^^^^^ J30003 import-selects-proprietary-class
        return getUnsafe();
    }
}
