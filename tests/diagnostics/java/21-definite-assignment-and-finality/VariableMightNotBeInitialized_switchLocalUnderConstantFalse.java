//! tests: J21001 switch-local-read-under-constant-false
//! verdict: javac 27.0.1.1 reject h=3ede56dd9b20b7d9 compiler.err.var.might.not.have.been.initialized@11:40
class SwitchLocalUnderConstantFalse {
    void run(int k) {
        if (false) {
            switch (k) {
                case 1:
                    int x = 1;
                    break;
                case 2:
                    System.out.println(x);
                    //~^ J21001 switch-local-read-under-constant-false
            }
        }
    }
}
