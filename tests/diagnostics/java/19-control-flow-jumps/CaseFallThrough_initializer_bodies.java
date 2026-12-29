//! tests: J19007 initializer-bodies
//! xlint: fallthrough
//! verdict: javac 27.0.1.1 accept h=d71a5ebd87f58ed2 compiler.warn.possible.fall-through.into.case@11:13 compiler.warn.possible.fall-through.into.case@21:13
class FallThroughInInitializers {
    static int s;

    static Runnable shared = () -> {
        switch (s) {
            case 1:
                s = 2;
            case 2:
            //~^ J19007 initializer-bodies
                s = 3;
        }
    };

    static {
        switch (s) {
            case 1:
                s = 2;
            case 2:
            //~^ J19007 initializer-bodies
                s = 3;
        }
    }
}
