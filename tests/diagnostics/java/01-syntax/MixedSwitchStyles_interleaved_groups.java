//! tests: J01065 interleaved-groups
//! verdict: javac 27.0.1.1 reject h=a08c1ee35361bc93 compiler.err.switch.mixing.case.types@9:13
// Recovery must retain the empty colon label and later colon group in source
// order even though javac rejects the intervening arrow rule.
class MixedSwitchStyles_interleaved_groups {
    void f(int n) {
        switch (n) {
            case 0:
            case 1 -> {}
//~^ J01065 interleaved-groups
            case 2: break;
        }
    }
}
