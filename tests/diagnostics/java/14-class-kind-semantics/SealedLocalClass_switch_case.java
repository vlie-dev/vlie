//! verdict: javac 27.0.1.1 reject h=357841a2cb1ef93a compiler.err.sealed.or.non.sealed.local.classes.not.allowed@6:17
class SwitchSealed {
    void f(int x) {
        switch (x) {
            case 1:
                sealed class Local {}
//~^ J14029 sealed-local-in-switch-case
                break;
        }
    }
}
