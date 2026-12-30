//! tests: J19007 group-of-an-unreachable-switch
//! xlint: fallthrough
//! verdict: javac 27.0.1.1 reject h=24ce9ab205172024 compiler.err.unreachable.stmt@7:9 compiler.warn.possible.fall-through.into.case@11:13 compiler.err.unreachable.stmt@18:23 compiler.warn.possible.fall-through.into.case@23:17
class Dead {
    void run(int x) {
        return;
        switch (x) {
        //~^ J20001
            case 1:
                x++;
            case 2:
            //~^ J19007 group-of-an-unreachable-switch
                x--;
        }
    }

    void loop(int x) {
        while (false) {
        //~^ J20001
            switch (x) {
                case 1:
                    x++;
                default:
                //~^ J19007 group-of-an-unreachable-switch
                    x--;
            }
        }
    }
}
