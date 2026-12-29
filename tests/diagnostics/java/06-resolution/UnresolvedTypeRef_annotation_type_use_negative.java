//! tests: J06007 resolved-type-use-annotation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=fa133b757bd73f14
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.List;

@Target({ElementType.TYPE_USE, ElementType.TYPE_PARAMETER})
@interface Tag {}

class Base {}

class Uses<@Tag T> extends @Tag Base {
    List<@Tag String> field;
    int @Tag [] array;
    <@Tag U> void generic() throws @Tag Exception {}
    void body(Object o) {
        List<@Tag String> local = null;
        Object cast = (@Tag String) o;
        Object created = new @Tag Object();
        boolean test = o instanceof @Tag String;
    }
    java.util.@Tag List<String> qualified;
}
