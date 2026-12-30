//! tests: J01065 after-failed-parse
//! verdict: javac 27.0.1.1 reject h=9bbd36bd8d009318 compiler.err.switch.mixing.case.types@7:37 compiler.err.illegal.start.of.expr@9:21
// javac checks the switch styles while it attributes, which it never does
// once the parse failed.
class Switches {
    void m(int i) {
        switch (i) { case 1: break; case 2 -> {} }
//~^ J01065
        int x = 1 + ;
//~^ J01008
    }
}
