//! tests: J13008 anonymous-class-creation
//! tests: J13008 anonymous-class-in-anonymous-method
//! verdict: javac 27.0.1.1 reject h=bc20410bbe9802ab compiler.err.does.not.override.abstract@19:31 compiler.err.does.not.override.abstract@23:48 compiler.err.does.not.override.abstract@27:56 compiler.err.does.not.override.abstract@35:49
// javac checks an anonymous class like any class that isn't abstract, and
// reports it at its body's `{`.
import java.util.AbstractList;
import java.util.List;

class Shapes {
    interface Shape {
        double area();
    }

    abstract static class Base<T> {
        abstract void take(T t);
        abstract int size();
    }

    Shape shape = new Shape() {};
//                            ^ J13008 anonymous-class-creation

    void build() {
        Base<String> base = new Base<String>() {
//                                             ^ J13008 anonymous-class-creation
            void take(String s) { }
        };
        List<String> list = new AbstractList<String>() {
//                                                     ^ J13008 anonymous-class-creation
            public String get(int i) {
                return "";
            }
        };
        Runnable outer = new Runnable() {
            public void run() {
                Runnable inner = new Runnable() {};
//                                              ^ J13008 anonymous-class-in-anonymous-method
            }
        };
    }
}
