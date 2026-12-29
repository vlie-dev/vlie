//! from: dnsjava/DohResolver.java
//! tests: J11003 stage-lambda-parameter
//! expect: none
//! verdict: javac 27.0.1.1 accept h=34ec68f29033ffc2
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.CompletionStage;
import java.util.function.Function;

class StageLambdaParameter {
    CompletionStage<String> finish(Integer value) { return null; }
    <T> CompletableFuture<T> fail(Throwable ex) { return null; }
    CompletionStage<String> run(CompletionStage<Integer> input) {
        return input.handle((value, error) -> {
            if (error != null) return this.<String>fail(error);
            else return finish(value);
        }).thenCompose(Function.identity());
    }
}
