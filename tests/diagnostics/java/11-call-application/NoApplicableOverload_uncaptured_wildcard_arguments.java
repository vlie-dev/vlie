//! verdict: javac 27.0.1.1 reject h=7ccb580a8bb6b75e compiler.err.cant.apply.symbols(-,kindname.method)@14:9 compiler.err.cant.apply.symbols(-,kindname.method)@23:9 compiler.err.cant.apply.symbols(-,kindname.method)@40:9 compiler.err.cant.apply.symbols(-,kindname.method)@53:9 compiler.err.prob.found.req(compiler.misc.incompatible.bounds,-)@55:15
import java.util.List;
import java.util.function.Function;
import java.util.function.Supplier;

class UncapturedWildcardArguments {
    static class Box<T> {}

    static <T> void accept(List<Class<T>> classes) {}

    static void accept(String s) {}

    static void nestedWildcard(List<Class<? extends Number>> classes) {
        accept(classes);
//~^ J11002 nested-wildcard-argument
    }

    static <T> void takeBox(Box<T> box) {}

    static void takeBox(String s) {}

    static <K extends Box<?>> void typeVarBoundWildcard(K box) {
        takeBox(box);
//~^ J11002 type-variable-bound-wildcard-argument
    }

    static <T extends Number> T num(Class<T> c) {
        return null;
    }

    static <T> T num(String s) {
        return null;
    }

    static <T> Class<? extends T> sub(Class<T> c) {
        return null;
    }

    static void boundMismatch(Class<CharSequence> c) {
        num(sub(c));
//~^ J11002 captured-wildcard-bound-mismatch
    }

    static <T extends Number> void supplyNum(Supplier<Class<T>> s) {}

    static void supplyNum(String s) {}

    static <A, B extends Number> void mapNum(Function<A, Class<B>> f) {}

    static void mapNum(String s) {}

    static void lambdaBoundMismatch(Class<? extends CharSequence> c) {
        supplyNum(() -> c);
//~^ J11002 lambda-wildcard-bound-mismatch
        mapNum(x -> c);
//~^ J10003 lambda-wildcard-bound-mismatch
    }
}
