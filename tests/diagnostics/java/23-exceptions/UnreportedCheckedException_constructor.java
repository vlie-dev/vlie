//! verdict: javac 27.0.1.1 reject h=c3d0575e37d1d3e4 compiler.err.unreported.exception.need.to.catch.or.throw@5:9
import java.io.*;
class T {
    void m() {
        new FileInputStream("x");
//      ^^^^^^^^^^^^^^^^^^^^^^^^ J23001 unreported-constructor-exception
    }
}
