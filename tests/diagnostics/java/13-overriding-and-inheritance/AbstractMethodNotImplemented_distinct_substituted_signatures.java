//! verdict: javac 27.0.1.1 reject h=9c6f8e953f9a4ca8 compiler.err.does.not.override.abstract@9:1
import java.util.List;

abstract class C<T> {
    abstract void f(T t);
    void f(List<Integer> s) {}
}

class D extends C<List<String>> {}
//~^ J13008
