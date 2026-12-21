// Flexible constructor bodies, final in Java 25 (JEP 513): statements that
// don't use `this` may come before the explicit `super()` call.
final class FlexibleConstructor extends Number {
    private final int value;

    FlexibleConstructor(int value) {
        if (value <= 0) {
            throw new IllegalArgumentException("not positive: " + value);
        }
        super();
        this.value = value;
    }

    @Override public int intValue() { return value; }
    @Override public long longValue() { return value; }
    @Override public float floatValue() { return value; }
    @Override public double doubleValue() { return value; }
}
