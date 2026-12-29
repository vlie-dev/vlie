//! tests: J01073 annotated-lambda-parameter-with-array-value
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c4b6a23ef997bad5
import java.util.function.Function;

@interface Tag {
    String[] value();
}

class Lam {
    Function<Integer, Integer> block() {
        return (@Tag({"-a", "b"}) Integer v) -> {
            return v + 1;
        };
    }

    Function<Integer, Integer> expression() {
        return (@Tag({"a"}) final Integer v) -> v + 1;
    }

    Object parenthesized() {
        return (new int[] {1});
    }
}
