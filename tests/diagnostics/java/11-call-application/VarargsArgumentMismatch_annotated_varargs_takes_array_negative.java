//! tests: J11004 annotated-varargs-takes-array
//! expect: none
//! verdict: javac 27.0.1.1 accept h=593020efac117e66
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target({ElementType.PARAMETER, ElementType.TYPE_USE})
@interface NonNull {}

class Permission {}

interface Controlled {
    default boolean hasAny(@NonNull Permission... permission) {
        return true;
    }
}

class Va {
    static final Permission[] BOTH = {new Permission()};

    boolean f(Controlled c, Permission[] permissions) {
        return c.hasAny(permissions) && c.hasAny(BOTH) && c.hasAny(new Permission());
    }

    static void array(@NonNull Permission[] ps) {}

    static void cStyle(@NonNull Permission ps[]) {}

    static void varargs(@NonNull Permission... ps) {}

    void g(Permission[] permissions) {
        array(permissions);
        cStyle(permissions);
        varargs(permissions);
        varargs(new Permission(), new Permission());
    }
}
