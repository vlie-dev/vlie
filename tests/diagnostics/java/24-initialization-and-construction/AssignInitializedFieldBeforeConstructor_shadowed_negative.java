//! tests: J24003 assignment-to-other-binding-before-super
//! expect: none
//! verdict: javac 27.0.1.1 accept h=67ae4ddb3887a49c
class ShadowedAssignment {
    int value = 1;

    ShadowedAssignment() {
        int value = 2;
        value = 3;
        super();
    }

    ShadowedAssignment(int value) {
        value = 2;
        super();
    }

    ShadowedAssignment(ShadowedAssignment other) {
        other.value = 2;
        super();
    }

    ShadowedAssignment(boolean flag) {
        class Local {
            int value = 1;
            void set() {
                value = 2;
            }
        }
        super();
    }
}
