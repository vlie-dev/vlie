//! tests: J15031 enum-constant
//! expect: none
//! verdict: javac 27.0.1.1 accept h=135e2b58da6e083e
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
enum Mode { ON, OFF }
@interface Switch { Mode value(); }
@interface Switches { Mode[] value(); }
@Target(ElementType.METHOD)
@interface Marked {}
class Holder {
    @Switch(Mode.ON) void on() {}
    @Switches({Mode.ON, Mode.OFF}) void both() {}
    @Marked void plain() {}
}
