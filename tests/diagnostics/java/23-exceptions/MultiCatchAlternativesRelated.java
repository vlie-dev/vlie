//! verdict: javac 27.0.1.1 reject h=3b72ff5184fc62dc compiler.err.multicatch.types.must.be.disjoint@6:30 compiler.err.multicatch.types.must.be.disjoint@9:40 compiler.warn.unreachable.catch@9:40
import java.io.*;
class T {
    void m() {
        try { new FileInputStream("x"); }
        catch (IOException | FileNotFoundException e) { }
//                           ^^^^^^^^^^^^^^^^^^^^^ J23008 subclass-after-superclass
        try { new FileInputStream("x"); }
        catch (FileNotFoundException | IOException e) { }
//                                     ^^^^^^^^^^^ J23008 superclass-after-subclass
    }
}
