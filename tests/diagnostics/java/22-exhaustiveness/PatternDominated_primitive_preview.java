//! preview: true
//! verdict: javac 27.0.1.1 reject h=6aae88d7f0983b64 compiler.err.pattern.dominated@7:18 compiler.err.duplicate.case.label@13:13 compiler.err.pattern.dominated@22:18 compiler.err.pattern.dominated@28:18 compiler.err.pattern.dominated@34:18 compiler.err.pattern.dominated@39:18 compiler.err.duplicate.case.label@48:13 compiler.err.duplicate.case.label@54:13 compiler.err.duplicate.case.label@60:13 compiler.err.duplicate.unconditional.pattern@69:18 compiler.err.duplicate.unconditional.pattern@74:18 compiler.err.unconditional.pattern.and.default@82:13 compiler.err.constant.label.not.compatible@90:18 compiler.err.pattern.or.enum.req@92:18 compiler.err.constant.label.not.compatible@97:18 compiler.err.constant.label.not.compatible@102:18
class PrimitiveSwitchLabels {
    void repeatedNarrowing(long value) {
        switch (value) {
            case int i -> {}
            case int j -> {}
//~^ J22003 primitive-pattern-dominated
            default -> {}
        }
        switch (value) {
            case 9223372036854775807L + 1L -> {}
            case -9223372036854775808L -> {}
//~^ J22004 primitive-duplicate-case
            default -> {}
        }
    }

    void dominatedPatterns(long l, Object o, int x) {
        switch (l) {
            case int i -> {}
            case byte b -> {}
//~^ J22003 primitive-pattern-dominated
            default -> {}
        }
        switch (o) {
            case Number n -> {}
            case int i -> {}
//~^ J22003 primitive-pattern-dominated
            default -> {}
        }
        switch (x) {
            case long v -> {}
            case 5 -> {}
//~^ J22003 primitive-pattern-dominated
        }
        switch (x) {
            case byte b -> {}
            case (byte) 5 -> {}
//~^ J22003 primitive-pattern-dominated
            default -> {}
        }
    }

    void duplicateLabels(float f, double d, boolean b) {
        switch (f) {
            case Float.NaN -> {}
            case 0.0f / 0.0f -> {}
//~^ J22004 primitive-duplicate-case
            default -> {}
        }
        switch (d) {
            case Double.NaN -> {}
            case 0.0 / 0.0 -> {}
//~^ J22004 primitive-duplicate-case
            default -> {}
        }
        switch (b) {
            case true -> {}
            case true -> {}
//~^ J22004 primitive-duplicate-case
            default -> {}
        }
    }

    void duplicateUnconditional(int x, boolean b) {
        switch (x) {
            case long l -> {}
            case int i -> {}
//~^ J22006 primitive-duplicate-unconditional
        }
        switch (b) {
            case Boolean bx -> {}
            case boolean by -> {}
//~^ J22006 primitive-duplicate-unconditional
        }
    }

    void unconditionalAndDefault(float f) {
        switch (f) {
            case double d -> {}
            default -> {}
//~^ J22007 primitive-unconditional-and-default
        }
    }

    void wideningConstantsAndVariable(long l, float f, double d) {
        long lv = 1L;
        switch (l) {
            case 1 -> {}
//~^ J22013 primitive-widening-constant
            case lv -> {}
//~^ J22012 primitive-variable-label
            default -> {}
        }
        switch (f) {
            case 1L -> {}
//~^ J22013 primitive-widening-constant
            default -> {}
        }
        switch (d) {
            case 1.0f -> {}
//~^ J22013 primitive-widening-constant
            default -> {}
        }
    }
}
