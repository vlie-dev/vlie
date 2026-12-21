class GuardedMultiPatternSwitchCase {
    int test(Object value) {
        switch (value) {
            case String _ when !((String) value).isEmpty():
            case Integer _, Byte _ when ((Number) value).intValue() > 0:
                return 1;
            default:
                return -1;
        }
    }
}
