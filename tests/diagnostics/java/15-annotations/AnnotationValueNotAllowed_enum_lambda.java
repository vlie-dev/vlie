//! verdict: javac 27.0.1.1 reject h=81330d426321dd5c compiler.err.expression.not.allowable.as.annotation.value@8:25 compiler.err.expression.not.allowable.as.annotation.value@11:24
import java.util.function.Function;
enum Mode { ON, OFF }
@interface Switch { Mode value(); }
@interface Label { String value(); }
class Holder {
    static String apply(Function<String, String> f) { return null; }
    @Switch(Mode.valueOf("ON"))
    //~^ J15029 method-call
    void mode() {}
    @Label(Holder.apply(x -> x))
    //~^ J15029 method-call
    void lambda() {}
}
