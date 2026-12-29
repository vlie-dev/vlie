//! tests: J21001 local-class-constructor-leaves-field
//! verdict: javac 27.0.1.1 reject h=887cdd2906af6fb8 compiler.err.var.might.not.have.been.initialized@12:13
class Holder {
    void make(boolean ready) {
        class Local {
            final int count;

            Local() {
                if (ready) {
                    count = 1;
                }
            }
//          ^ J21001 local-class-constructor-leaves-field
        }
        new Local();
    }
}
