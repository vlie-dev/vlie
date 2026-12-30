//! tests: J15040 type-use-target
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a5f2c5abe033a2d7
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.List;
class Holder {
    @Target(ElementType.TYPE_USE)
    @interface Use {}
    @interface Plain {}
    List<@Use String> names;
    String @Use [] values;
    @Plain String field;
    <@Plain T> void generic(@Plain T value) {}
    Object make() {
        return new @Use Object();
    }
}
