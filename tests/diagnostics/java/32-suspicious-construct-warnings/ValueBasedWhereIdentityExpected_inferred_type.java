//! tests: J32006 inferred-type
//! verdict: javac 25.0.5 accept h=8dd59b3208e63fd9 compiler.warn.attempt.to.use.value.based.where.identity.expected@9:34 compiler.warn.attempt.to.use.value.based.where.identity.expected@11:9 compiler.warn.attempt.to.use.value.based.where.identity.expected@11:38 compiler.warn.attempt.to.use.value.based.where.identity.expected@11:41 compiler.warn.attempt.to.use.value.based.where.identity.expected@15:9 compiler.warn.attempt.to.use.value.based.where.identity.expected@17:14 compiler.warn.attempt.to.use.value.based.where.identity.expected@20:17 compiler.warn.attempt.to.use.value.based.where.identity.expected@20:53 compiler.warn.attempt.to.use.value.based.where.identity.expected@23:17 compiler.warn.attempt.to.use.value.based.where.identity.expected@23:65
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
