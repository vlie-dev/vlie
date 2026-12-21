//! tests: J13004 void-return-replaced
//! tests: J13004 generic-return-with-other-arguments
//! verdict: javac 25.0.5 reject h=6adff7850ebef8fc compiler.err.override.incompatible.ret(compiler.misc.cant.override,-)@15:9 compiler.err.override.incompatible.ret(compiler.misc.cant.override,-)@20:19
import java.util.List;

class Base {
    void run() {}

    List<String> names() {
        return null;
    }
}

class Derived extends Base {
    int run() {
//      ^^^ J13004 void-return-replaced
        return 0;
    }

    List<Integer> names() {
//                ^^^^^ J13004 generic-return-with-other-arguments
        return null;
    }
}
