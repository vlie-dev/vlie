//! tests: J11008 null-for-object-varargs
//! verdict: javac 25.0.5 accept h=e3d26190ea15f364 compiler.warn.inexact.non-varargs.call@7:15
class Log {
    void print(Object... values) {}

    void run() {
        print(null);
        //~^ J11008 null-for-object-varargs
    }
}
