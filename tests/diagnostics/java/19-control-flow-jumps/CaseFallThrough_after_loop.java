//! tests: J19007 group-ends-in-loop-that-completes
//! xlint: fallthrough
//! verdict: javac 27.0.1.1 accept h=40ba0425986bbdfa compiler.warn.possible.fall-through.into.case@13:13 compiler.warn.possible.fall-through.into.case@18:13 compiler.warn.possible.fall-through.into.case@23:13 compiler.warn.possible.fall-through.into.case@28:13 compiler.warn.possible.fall-through.into.case@36:13 compiler.warn.possible.fall-through.into.case@44:13
class Loops {
    static final boolean RUNNING = true;

    void run(int x, int[] xs) {
        switch (x) {
            case 1:
                while (x > 0) {
                    x--;
                }
            case 2:
            //~^ J19007 group-ends-in-loop-that-completes
                for (int i = 0; i < x; i++) {
                    x++;
                }
            case 3:
            //~^ J19007 group-ends-in-loop-that-completes
                for (int v : xs) {
                    x += v;
                }
            case 4:
            //~^ J19007 group-ends-in-loop-that-completes
                do {
                    x--;
                } while (x > 0);
            case 5:
            //~^ J19007 group-ends-in-loop-that-completes
                while (RUNNING) {
                    if (x > 9) {
                        break;
                    }
                    x++;
                }
            case 6:
            //~^ J19007 group-ends-in-loop-that-completes
                outer:
                for (;;) {
                    for (;;) {
                        break outer;
                    }
                }
            default:
            //~^ J19007 group-ends-in-loop-that-completes
                x--;
        }
    }
}
