//! tests: J08002 constant-variable-in-range
//! expect: none
//! verdict: javac 27.0.1.1 accept h=edabd23a5d5bcd27
class P {
    static final int LIMIT = 100;

    void f() {
        final int k = 5;
        byte b = k;
        byte c = LIMIT + 27;
        char d = 'a' + 1;
        short e = (short) 1 + k;
        byte g = true ? 1 : k;
    }
}
