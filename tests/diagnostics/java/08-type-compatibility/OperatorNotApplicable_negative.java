//! tests: J08008 operators-that-apply
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7f050c2da242520a
class P {
    void f(byte b, String str, boolean z, char c, Integer n, long l) {
        b += 1;
        str += 1;
        str += z;
        z &= true;
        c++;
        --b;
        int k = n + 1;
        boolean e = n == 1;
        l = l >> 2;
        int sh = 1 << 2L;
        String cat = c + str;
        boolean ne = str != null;
    }
}
