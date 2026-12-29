//! tests: J19007 group-falls-into-next-label
//! xlint: fallthrough
//! verdict: javac 27.0.1.1 accept h=7e81e6fb652035d4 compiler.warn.possible.fall-through.into.case@9:13 compiler.warn.possible.fall-through.into.case@17:13 compiler.warn.possible.fall-through.into.case@20:13
class Steps {
    void run(int x) {
        switch (x) {
            case 1:
                x++;
            case 2:
            //~^ J19007 group-falls-into-next-label
                x--;
                break;
            case 3:
            case 4:
                x++;
                // falls through
            case 5:
            //~^ J19007 group-falls-into-next-label
                x++;
            default:
            //~^ J19007 group-falls-into-next-label
                x--;
        }
    }
}
