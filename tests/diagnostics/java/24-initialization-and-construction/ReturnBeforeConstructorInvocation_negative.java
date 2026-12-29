//! tests: J24006 return-in-lambda-in-prologue
//! tests: J24002 field-assignment-and-static-call-in-prologue
//! expect: none
//! verdict: javac 27.0.1.1 accept h=601c9f18390d707d
class A {
    int x;
    static int twice(int v) { return v * 2; }
    A(int v) {
        Runnable r = () -> { return; };
        this.x = twice(v);
        super();
    }
}
