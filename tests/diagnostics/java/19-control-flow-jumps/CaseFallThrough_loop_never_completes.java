//! tests: J19007 group-ends-in-loop-that-never-completes
//! expect: none
//! xlint: fallthrough
//! verdict: javac 27.0.1.1 accept h=59d60c3afd94b355
class Spinners {
    static final boolean RUNNING = true;

    void run(int x) {
        switch (x) {
            case 1:
                while (RUNNING) {
                    x++;
                }
            case 2:
                for (;;) {
                    for (;;) {
                        break;
                    }
                }
            case 3:
                do {
                    x++;
                } while (true);
            case 4:
                switch (x) {
                    case 0:
                        x++;
                        break;
                    default:
                        return;
                }
                return;
            case 5:
                inner:
                {
                    break inner;
                }
                throw new IllegalStateException();
            default:
                x--;
        }
    }
}
