import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target({ElementType.TYPE_USE, ElementType.LOCAL_VARIABLE})
@interface Marker {}

record Box(Object value) {}

class AnnotatedPattern {
    boolean test(Object value) {
        return value instanceof @Marker String
                || value instanceof @Marker String s
                || value instanceof Box(@Marker final var v)
                || value instanceof Box(@Marker _);
    }
}
