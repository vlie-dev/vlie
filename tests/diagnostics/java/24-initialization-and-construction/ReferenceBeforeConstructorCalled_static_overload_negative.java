//! tests: J24002 static-overload-of-an-instance-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2220f4636dd0b027
// A call in an explicit constructor invocation's arguments that overload
// resolution selects as a static method is no use of the instance, though
// an instance method of the same name exists: `this(canonicalName(name),
// ..)` calls the static `canonicalName(String)` (JLS 8.8.7.1, 15.12.3,
// REQ-6871). error-prone's `BugCheckerInfo` is the shape.
class Info {
    private final String name;

    Info(Class<?> checker) {
        this(canonicalName(checker.getSimpleName()), checker);
    }

    private Info(String name, Class<?> checker) {
        this.name = name;
    }

    String canonicalName() {
        return name;
    }

    static String canonicalName(String className) {
        return className;
    }
}
