//! tests: J01029 type-arguments-in-method-references-and-calls
//! expect: none
//! verdict: javac 27.0.1.1 accept h=104996d490044728
import java.util.List;
import java.util.function.IntFunction;
import java.util.function.Supplier;

class TypeArgumentContinuations {
    <T> TypeArgumentContinuations() {}
    <T> T value() { return null; }

    void check(int a, int b, int[] c) {
        boolean comparison = a < b && b > c[0];
        boolean rightShift = a < b >> c[0];
        boolean unsignedRightShift = a < b >>> c[0];
        this.<List<String>>value();
        this.<List<List<String>>>value();
        new <List<String>> @Mark TypeArgumentContinuations();
        Supplier<List<List<String>>> call = this::<List<List<String>>>value;
        Supplier<Box<List<String>>> two = Box<List<String>>::new;
        Supplier<Box<List<List<String>>>> three = Box<List<List<String>>>::new;
        java.util.function.Function<Box<String>.Inner<Integer>, Integer> qualified = Box<String>.Inner<Integer>::get;
        IntFunction<Box<?>[]> array = Box<?>[]::new;
    }

    @java.lang.annotation.Target(java.lang.annotation.ElementType.TYPE_USE)
    @interface Mark {}
    static class Box<T> {
        class Inner<U> { U get() { return null; } }
    }
}
