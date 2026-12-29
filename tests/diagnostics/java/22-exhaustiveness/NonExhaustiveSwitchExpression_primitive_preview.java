//! preview: true
//! verdict: javac 27.0.1.1 reject h=1950f70c54b4a3b6 compiler.err.not.exhaustive.details@5:16 compiler.err.not.exhaustive.details@12:16 compiler.err.not.exhaustive.details@19:16 compiler.err.not.exhaustive.details@27:16 compiler.err.not.exhaustive.details@34:16 compiler.err.not.exhaustive.details@41:16
class PrimitiveSwitchExhaustiveness {
    int missingFalse(boolean b) {
        return switch (b) {
//~^ J22001 primitive-preview-not-exhaustive
            case true -> 1;
        };
    }

    int missingTrueBoxed(Boolean b) {
        return switch (b) {
//~^ J22001 primitive-preview-not-exhaustive
            case false -> 1;
        };
    }

    int guardedBoolean(boolean b, boolean cond) {
        return switch (b) {
//~^ J22001 primitive-preview-not-exhaustive
            case boolean x when cond -> 1;
            case false -> 2;
        };
    }

    int intToFloatLossy(int x) {
        return switch (x) {
//~^ J22001 primitive-preview-not-exhaustive
            case float f -> 1;
        };
    }

    int longToDoubleLossy(long l) {
        return switch (l) {
//~^ J22001 primitive-preview-not-exhaustive
            case double d -> 1;
        };
    }

    int boxedIntToFloatLossy(Integer wi) {
        return switch (wi) {
//~^ J22001 primitive-preview-not-exhaustive
            case float f -> 1;
        };
    }
}
