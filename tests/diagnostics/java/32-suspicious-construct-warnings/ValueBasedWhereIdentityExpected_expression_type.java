//! tests: J32006 written-expression-type
//! verdict: javac 27.0.1.1 accept h=6f66ef114a310841 compiler.warn.attempt.to.use.value.based.where.identity.expected@10:30 compiler.warn.attempt.to.use.value.based.where.identity.expected@15:38 compiler.warn.attempt.to.use.value.based.where.identity.expected@20:39 compiler.warn.attempt.to.use.value.based.where.identity.expected@26:39 compiler.warn.attempt.to.use.value.based.where.identity.expected@28:43 compiler.warn.attempt.to.use.value.based.where.identity.expected@28:43 compiler.warn.attempt.to.use.value.based.where.identity.expected@34:28 compiler.warn.attempt.to.use.value.based.where.identity.expected@36:17 compiler.warn.attempt.to.use.value.based.where.identity.expected@36:52 compiler.warn.attempt.to.use.value.based.where.identity.expected@36:72
import java.lang.ref.WeakReference;
import java.util.List;
import java.util.WeakHashMap;
import java.util.function.Supplier;

class ExpressionTypes {
    Object cast(Object o) {
        return (WeakReference<Integer>) o;
        //~^ J32006 written-expression-type
    }

    Object intersection(Object o) {
        return (Runnable & Comparable<WeakReference<Integer>>) o;
        //~^ J32006 written-expression-type
    }

    void pattern(java.util.Map<Integer, String> map) {
        if (map instanceof WeakHashMap<Integer, String> weak) {
        //~^ J32006 written-expression-type
        }
    }

    void creation(Integer boxed) {
        Object plain = new WeakHashMap<Integer, String>();
        //~^ J32006 written-expression-type
        Object anonymous = new WeakHashMap<Integer, String>() {};
        //~^ J32006 written-expression-type
        //~^^ J32006 written-expression-type
    }

    void typeArguments() {
        List.<WeakReference<Integer>>of();
        //~^ J32006 written-expression-type
        Supplier<List<WeakReference<Integer>>> s = List::<WeakReference<Integer>>of;
        //~^ J32006 written-expression-type
        //~^^ J32006 inferred-type
        //~^^^ J32006 written-declared-type
    }
}
