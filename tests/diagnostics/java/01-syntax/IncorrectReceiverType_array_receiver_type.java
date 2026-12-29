//! verdict: javac 27.0.1.1 reject h=3fa14892ef258260 compiler.err.incorrect.receiver.type@7:25 compiler.err.incorrect.receiver.type@9:33 compiler.err.incorrect.receiver.type@11:39 compiler.err.incorrect.receiver.type@13:38
import java.util.List;

class Receivers {
    @interface A {}

    void array(Receivers[] this) {}
//             ^ J01097 array-receiver-type
    void twoDimensions(Receivers[][] this) {}
//                     ^ J01097 array-receiver-type
    void annotatedDimension(Receivers @A [] this) {}
//                          ^ J01097 array-receiver-type
    void parameterized(java.util.List<String> this) {}
//                     ^ J01097 parameterized-receiver-type
}
