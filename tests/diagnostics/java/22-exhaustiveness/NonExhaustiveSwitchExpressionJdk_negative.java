//! tests: J22001 all-jdk-sealed-subtypes
//! expect: none
//! verdict: javac 27.0.1.1 accept h=7ca3adc0a146846b
import java.lang.constant.*;

class U {
    int f(ConstantDesc d) {
        return switch (d) {
            case ClassDesc c -> 1;
            case MethodHandleDesc m -> 2;
            case MethodTypeDesc t -> 3;
            case DynamicConstantDesc<?> x -> 4;
            case Double x -> 5;
            case Float x -> 6;
            case Integer x -> 7;
            case Long x -> 8;
            case String x -> 9;
        };
    }
}
