//! tests: J10002 numeric-conditional-lambda-return
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d75539cd4fbe0c50
import java.util.List;
import java.util.Map;
import java.util.stream.Collectors;
class NumericCondLambda {
    Map<String, Double> compute(List<String> keys, boolean flag, float f, double d) {
        return keys.stream().collect(Collectors.toMap(k -> k, k -> flag ? f : d));
    }
}
