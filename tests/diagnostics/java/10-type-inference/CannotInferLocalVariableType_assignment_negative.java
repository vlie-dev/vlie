//! tests: J10004 assignment-initializer
//! expect: none
//! verdict: javac 27.0.1.1 accept h=93e190c1147c5359
class C {
    int x;
    long y;
    void m() {
        var v = x = 1;
        var w = y = 2;
        long check = w;
        int i = v;
    }
}
