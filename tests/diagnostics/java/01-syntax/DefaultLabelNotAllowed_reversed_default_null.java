//! verdict: javac 27.0.1.1 reject h=6d63c28ab51f543b compiler.err.default.label.not.allowed@5:18 compiler.err.invalid.case.label.combination@5:27
class ReversedDefaultNull {
    void f(Object x) {
        switch (x) {
            case default, null -> {}
//               ^^^^^^^ J01081 reversed-default-null
//                        ^^^^ J22011 null-after-default
        }
    }
}
