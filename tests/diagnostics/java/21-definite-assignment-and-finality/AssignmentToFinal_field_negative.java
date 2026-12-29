//! tests: J21006 blank-final-field-in-constructor
//! expect: none
//! verdict: javac 27.0.1.1 accept h=344af5fa17af6509
class T {
    final int a;
    final int b;
    static final Object S;
    static { S = new Object(); }
    T() {
        a = 1;
        this.b = 2;
    }
}
