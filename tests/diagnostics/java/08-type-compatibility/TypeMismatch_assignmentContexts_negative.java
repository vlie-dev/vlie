//! tests: J08001 assignment-contexts-compatible
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a4731eebf20f81f4
class A {
    static final int K = 3;
    byte field = K;
    long widened = 1;
    Object boxed = 1;
    int[] arr = { 1, 'c' };
    char[] chars = { 'a', K };

    <T extends CharSequence> T same(T t) { return t; }
    int fromChar(char c) { return c; }

    void ok(byte b, Integer boxedInt, Boolean flag, int[] a) {
        int i = b;
        long l = i;
        l = b;
        Object o = flag ? 1 : "x";
        int fromBoxed = boxedInt;
        if (flag) { }
        while (flag) { break; }
        int pick = flag ? 1 : 'c';
        int e = a[b];
        int f = a['c'];
        int g = a[boxedInt];
        Number n = flag ? 1 : 2L;
    }
}
