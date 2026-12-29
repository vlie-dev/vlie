//! verdict: javac 27.0.1.1 reject h=2bfd4d4b574c2acb compiler.err.not.exhaustive.details@7:16
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDesc;

class U {
    int f(ConstantDesc d) {
        return switch (d) {
//             ^^^^^^ J22001 jdk-sealed-subtype-missing
            case ClassDesc c -> 1;
            case String x -> 2;
        };
    }
}
