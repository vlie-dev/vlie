//! tests: J11008 subtype-array-for-object-varargs
//! verdict: javac 27.0.1.1 accept h=5e6b698c5e7a4462 compiler.warn.inexact.non-varargs.call@7:24 compiler.warn.inexact.non-varargs.call@9:25
class Log {
    void print(String prefix, Object... values) {}

    void run(String[] names) {
        print("names", names);
        //~^ J11008 subtype-array-for-object-varargs
        print("nested", new Object[0][]);
        //~^ J11008 subtype-array-for-object-varargs
    }
}
