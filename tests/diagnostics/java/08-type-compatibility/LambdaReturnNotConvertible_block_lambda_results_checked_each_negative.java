//! tests: J08009 block-lambda-results-checked-each
//! expect: none
//! verdict: javac 27.0.1.1 accept h=025edcea73f00c55
// A block lambda's result expressions are each checked against the function
// type's result and each bounds `U`; no common type of the results is formed,
// so a result that is a capture doesn't turn the lambda `void` (JLS 15.27.3,
// 18.2.1; spring's `AbstractHandlerMapping`, `ClientCodecConfigurerTests`).
import java.util.Optional;

class BlockLambdaResultsCheckedEach {
    static final Object NO_OP = new Object();

    Optional<?> inner() {
        return Optional.empty();
    }

    Optional<Object> handle(Optional<String> outer, boolean flag) {
        return outer.flatMap(value ->
                inner().map(handler -> {
                    if (flag) {
                        return NO_OP;
                    }
                    return handler;
                }));
    }

    Object standalone(boolean flag) {
        return inner().map(handler -> {
            if (flag) {
                return NO_OP;
            }
            return handler;
        });
    }
}
