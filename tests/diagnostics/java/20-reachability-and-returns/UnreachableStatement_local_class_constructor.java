//! tests: J20001 statement-after-return-in-local-class-constructor
//! verdict: javac 25.0.5 reject h=afce5d919131ab50 compiler.err.unreachable.stmt@9:17
class Outer {
    void m() {
        class Local {
            int value;
            Local() {
                return;
                value = 1;
//              ^^^^^^^^^^ J20001 statement-after-return-in-local-class-constructor
            }
            Local(int value) {
                this.value = value;
            }
        }
    }
}
