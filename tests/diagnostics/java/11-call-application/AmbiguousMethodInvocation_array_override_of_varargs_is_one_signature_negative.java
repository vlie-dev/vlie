//! tests: J11006 array-override-of-varargs-is-one-signature
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d5e1dc0f24d2bbea
interface Routes {
    String status(int code, Class<?> type, String method, Class<?>... parameterTypes);
}

abstract class DefaultRoutes implements Routes {
    @Override
    public String status(int code, Class<?> type, String method, Class<?>[] parameterTypes) {
        return method;
    }
}

// Condition: whether a method is variable arity is no part of its signature
// (JLS 8.4.2), so the override that declares a plain array parameter and the
// varargs method it overrides are one method, not two overloads.
abstract class AnnotatedRoutes extends DefaultRoutes {
    String route(Class<?> type, Class<?>[] arguments) {
        return status(404, type, "missing", arguments);
    }
}
