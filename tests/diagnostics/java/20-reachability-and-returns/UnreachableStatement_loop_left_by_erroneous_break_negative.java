//! tests: J20001 loop-left-by-erroneous-break
//! verdict: javac 27.0.1.1 reject h=3834ece74004ee3c compiler.err.break.outside.switch.expression@7:25
class Checks {
    int t(int i) {
        OUT: while (true) {
            return switch (i) {
                case 0: break OUT;
//~^ J19002
                default: yield 0;
            };
        }
        return -1;
    }
}
