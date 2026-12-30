//! tests: J23007 function-type-declares-exception
//! expect: none
//! verdict: javac 27.0.1.1 accept h=20ab620082c35c72
import java.io.IOException;
import java.util.concurrent.Callable;
class T {
    interface IoAction { void run() throws IOException; }
    static void q() throws IOException { }
    static int n() throws Exception { return 1; }
    void p() {
        IoAction a = T::q;
        Callable<Integer> c = T::n;
    }
}
