//! tests: J21006 single-catch-parameter
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e69a9fa17c38be9f
// JLS §11.2.3: only a *multi*-catch parameter is implicitly final. A
// single-type catch parameter is an ordinary local variable and may be
// reassigned inside the catch block.
class MyException extends RuntimeException {}
class T {
    void f() {
        try {
            throw new MyException();
        } catch (MyException e) {
            e = new MyException();
            throw e;
        }
    }
}
