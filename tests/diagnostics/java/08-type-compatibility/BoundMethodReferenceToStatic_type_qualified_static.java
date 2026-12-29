//! tests: J08046 type-qualified-static
//! expect: none
//! verdict: javac 27.0.1.1 accept h=053d094c0fd92787
import java.util.function.Function;

class BoundMethodReferenceToStaticValid {
    Function<Object, String> f = String::valueOf;
}
