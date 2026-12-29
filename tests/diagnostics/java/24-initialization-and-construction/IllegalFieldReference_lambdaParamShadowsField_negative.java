//! tests: J24001 field-init-lambda-param-shadows-field
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7847d09f7a3f35d2
import java.util.function.Function;
class LambdaShadowsField {
    private final Function<String, Integer> fn = target -> {
        String local = target;
        return local.length();
    };
    private final String target = "field";
    private final String local = "field2";
    int use() { return fn.apply(target) + local.length(); }
}
