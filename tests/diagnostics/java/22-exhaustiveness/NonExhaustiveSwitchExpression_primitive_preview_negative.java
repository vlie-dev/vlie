//! tests: J22001 primitive-preview-exhaustive
//! preview: true
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d24b1f366c95246e
class PrimitiveSwitchExhaustiveValid {
    int bothBool(boolean b) {
        return switch (b) {
            case true -> 1;
            case false -> 2;
        };
    }

    int bothBoxedBool(Boolean b) {
        return switch (b) {
            case true -> 1;
            case false -> 2;
        };
    }

    int boxedBoolUnboxedPattern(Boolean b) {
        return switch (b) {
            case boolean x -> 1;
        };
    }

    int intToDoubleExact(int x) {
        return switch (x) {
            case double d -> 1;
        };
    }

    int intToLongExact(int x) {
        return switch (x) {
            case long l -> 1;
        };
    }

    int intToNumber(int x) {
        return switch (x) {
            case Number n -> 1;
        };
    }

    int floatToDoubleExact(float f) {
        return switch (f) {
            case double d -> 1;
        };
    }

    int boxedIntToInt(Integer wi) {
        return switch (wi) {
            case int i -> 1;
        };
    }

    int boxedIntToLong(Integer wi) {
        return switch (wi) {
            case long l -> 1;
        };
    }

    int boolStatement(boolean b) {
        switch (b) {
            case true -> {
                return 1;
            }
            case false -> {
                return 2;
            }
        }
    }
}
