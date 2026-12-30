//! tests: J08043 malformed-return-operand
//! verdict: javac 27.0.1.1 reject h=a83eaaec049daeb1 compiler.err.illegal.char@8:20 compiler.err.illegal.start.of.expr@15:20
// The parser reports the operand it can't read, and javac reports the value
// at that same position, so only the syntax error stays.
class Main {
    void character() {
        Runnable task = () -> {
            return #;
//~^ J00001
        };
    }

    void parenthesis() {
        Runnable task = () -> {
            return );
//~^ J01008
        };
    }
}
