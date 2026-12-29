//! verdict: javac 27.0.1.1 reject h=98637bdbc645681d compiler.err.duplicate.case.label@7:13
class Bits {
    static int classify(int value) {
        switch (value) {
            case -1:
                return 0;
            case 0xFFFF_FFFF:
//          ^^^^^^^^^^^^^^^^ J22004 hexadecimal-literal-bits
                return 1;
            default:
                return 2;
        }
    }
}
