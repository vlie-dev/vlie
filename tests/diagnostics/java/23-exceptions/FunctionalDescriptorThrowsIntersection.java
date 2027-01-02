//! verdict: javac 27.0.1.1 reject h=6cc171f70f5c04d3 compiler.err.incompatible.thrown.types.in.mref@33:33
import java.io.FileNotFoundException;
import java.io.IOException;
import java.sql.SQLException;

public class FunctionalDescriptorThrowsIntersection {
    interface A {
        int run() throws IOException;
    }

    interface B {
        int run() throws SQLException;
    }

    interface C {
        int run() throws FileNotFoundException;
    }

    interface EmptyIntersection extends A, B {}

    interface NarrowIntersection extends A, C {}

    static int throwFnf() throws FileNotFoundException {
        return 1;
    }

    static int throwIo() throws IOException {
        return 2;
    }

    void test() {
        NarrowIntersection ok = FunctionalDescriptorThrowsIntersection::throwFnf;
        EmptyIntersection bad = FunctionalDescriptorThrowsIntersection::throwIo; //~ J23007
    }
}
