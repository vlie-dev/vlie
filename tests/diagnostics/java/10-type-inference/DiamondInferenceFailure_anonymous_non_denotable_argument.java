//! verdict: javac 27.0.1.1 reject h=119b1116b15f9923 compiler.err.cant.apply.diamond.1(compiler.misc.diamond,-)@15:16 compiler.err.cant.apply.diamond.1(compiler.misc.diamond,-)@17:16 compiler.err.cant.apply.diamond.1(compiler.misc.diamond,-)@19:17
import java.util.List;
import java.util.Map;

class AnonymousDiamonds {
    static class Box<T> {
        Box(T t) {}
    }

    static class Pair<A, B> {
        Pair(A a, B b) {}
    }

    void make(List<?> any, List<? extends Number> numbers, Map<?, ?> map) {
        new Box<>(any) {};
        //~^ J10001 anonymous-non-denotable-argument
        new Box<>(numbers) {};
        //~^ J10001 anonymous-non-denotable-argument
        new Pair<>(any, map) {};
        //~^ J10001 anonymous-non-denotable-argument
    }
}
