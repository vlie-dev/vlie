//! tests: J01042 if-as-switch-rule-body
//! verdict: javac 27.0.1.1 reject h=e9fecbdf18bbfed5 compiler.err.switch.case.unexpected.statement@6:23
class Rules {
    void run(int i) {
        switch (i) {
            case 0 -> if (true);
//                    ^^ J01042 if-as-switch-rule-body
        }
    }
}
