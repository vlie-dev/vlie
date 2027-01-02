//! tests: J09010 colon-switch-local-class
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 reject h=901fe3c9a103e868 compiler.warn.raw.class.use@14:17 compiler.err.improperly.formed.type.param.missing@16:30 compiler.warn.raw.class.use@16:30
class ColonSwitchRawLocal {
    static class Local {}

    static void test(int n) {
        switch (n) {
            case 0:
                Local outerBefore;
                class Local<T> {
                    class Member<U> {}
                }
                Local rawLocal;
                //~^ J09010 colon-switch-local-class
                Local<String>.Member rawMember;
                //~^ J09008
                //~^^ J09010 colon-switch-local-class
                Local<String> typedLocal;
                break;
            default:
                Local outerAfter;
                break;
        }
    }
}
