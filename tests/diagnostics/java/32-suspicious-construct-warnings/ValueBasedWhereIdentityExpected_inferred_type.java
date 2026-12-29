//! release: 25
//! tests: J32006 inferred-type
//! verdict: javac 25.0.5 accept h=4f223208fb582791 compiler.warn.attempt.to.use.value.based.where.identity.expected@10:34 compiler.warn.attempt.to.use.value.based.where.identity.expected@12:9 compiler.warn.attempt.to.use.value.based.where.identity.expected@12:38 compiler.warn.attempt.to.use.value.based.where.identity.expected@12:41 compiler.warn.attempt.to.use.value.based.where.identity.expected@16:9 compiler.warn.attempt.to.use.value.based.where.identity.expected@18:14 compiler.warn.attempt.to.use.value.based.where.identity.expected@21:17 compiler.warn.attempt.to.use.value.based.where.identity.expected@21:53 compiler.warn.attempt.to.use.value.based.where.identity.expected@24:17 compiler.warn.attempt.to.use.value.based.where.identity.expected@24:65
import java.lang.ref.WeakReference;
import java.util.List;
import java.util.function.Consumer;
import java.util.function.Function;

class InferredTypes {
    void body(Integer boxed, List<? extends WeakReference<Integer>> list) {
    //~^ J32006 written-declared-type
        var local = new WeakReference<>(boxed);
        //~^ J32006 inferred-type
        //~^^ J32006 inferred-type
        //~^^^ J32006 argument-to-identity-parameter
        var captured = list.get(0);
        //~^ J32006 inferred-type
        for (var each : list) {
        //~^ J32006 inferred-type
        }
        Consumer<WeakReference<Integer>> implicit = x -> {};
        //~^ J32006 written-declared-type
        //~^^ J32006 inferred-type
        Function<Integer, WeakReference<Integer>> constructor = WeakReference::new;
        //~^ J32006 written-declared-type
        //~^^ J32006 inferred-type
    }
}
