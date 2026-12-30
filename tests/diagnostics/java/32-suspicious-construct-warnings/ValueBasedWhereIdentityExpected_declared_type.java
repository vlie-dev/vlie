//! tests: J32006 written-declared-type
//! verdict: javac 27.0.1.1 accept h=174804752aab3940 compiler.warn.attempt.to.use.value.based.where.identity.expected@9:18 compiler.warn.attempt.to.use.value.based.where.identity.expected@11:16 compiler.warn.attempt.to.use.value.based.where.identity.expected@13:9 compiler.warn.attempt.to.use.value.based.where.identity.expected@15:27 compiler.warn.attempt.to.use.value.based.where.identity.expected@17:32 compiler.warn.attempt.to.use.value.based.where.identity.expected@20:18 compiler.warn.attempt.to.use.value.based.where.identity.expected@25:33 compiler.warn.attempt.to.use.value.based.where.identity.expected@29:19 compiler.warn.attempt.to.use.value.based.where.identity.expected@31:22 compiler.warn.attempt.to.use.value.based.where.identity.expected@33:27 compiler.warn.attempt.to.use.value.based.where.identity.expected@36:17 compiler.warn.attempt.to.use.value.based.where.identity.expected@36:64 compiler.warn.attempt.to.use.value.based.where.identity.expected@41:35
import java.lang.ref.WeakReference;
import java.util.List;
import java.util.WeakHashMap;
import java.util.function.Consumer;

class DeclaredTypes {
    WeakReference<Integer> field;
    //~^ J32006 written-declared-type
    WeakHashMap<Integer, String> map;
    //~^ J32006 written-declared-type
    List<WeakReference<Integer>> nested;
    //~^ J32006 written-declared-type
    WeakReference<Integer>[] array;
    //~^ J32006 written-declared-type
    java.lang.ref.WeakReference<Long> qualified;
    //~^ J32006 written-declared-type

    WeakReference<Integer> result() {
    //~^ J32006 written-declared-type
        return null;
    }

    void parameter(WeakReference<Integer> p) {
    //~^ J32006 written-declared-type
    }

    void body(List<WeakReference<Integer>> list) {
    //~^ J32006 written-declared-type
        WeakReference<Integer> local = null;
        //~^ J32006 written-declared-type
        for (WeakReference<Integer> each : list) {
        //~^ J32006 written-declared-type
        }
        Consumer<WeakReference<Integer>> typed = (WeakReference<Integer> x) -> {};
        //~^ J32006 written-declared-type
        //~^^ J32006 written-declared-type
    }

    record Component(WeakReference<Integer> reference) {
    //~^ J32006 written-declared-type
    }
}
