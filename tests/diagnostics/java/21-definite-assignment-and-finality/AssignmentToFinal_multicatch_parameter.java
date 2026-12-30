//! verdict: javac 27.0.1.1 reject h=80966abbfeccc250 compiler.err.multicatch.parameter.may.not.be.assigned@11:13
// JLS §11.2.3: a *multi*-catch parameter is implicitly final and may not be
// reassigned inside the catch block.
class MyExceptionA extends RuntimeException {}
class MyExceptionB extends RuntimeException {}
class T {
    void f() {
        try {
            throw new MyExceptionA();
        } catch (MyExceptionA | MyExceptionB e) {
            e = new MyExceptionA();
         // ^^^^^^^^^^^^^^^^^^^^^^ J21006
            throw e;
        }
    }
}
