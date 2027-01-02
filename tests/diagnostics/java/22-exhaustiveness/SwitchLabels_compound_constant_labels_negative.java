//! expect: none
//! tests: J22003 compound-selector-guarded-constant-clean
//! tests: J22004 compound-selector-guarded-constant-clean
//! tests: J22013 compound-selector-guarded-constant-clean
//! verdict: javac 27.0.1.1 accept h=fd2168bd3a4ef39f

import java.io.Serializable;

class SwitchLabelsCompoundConstantLabelsNegative {
    void guardedPatternDoesNotDominateConstant(Object o) {
        switch ((Integer & Serializable) o) {
            case Integer i when i != null -> {}
            case 1 -> {}
            default -> {}
        }
    }

    void distinctConstantsOnBoxedIntersection(Object o) {
        switch ((Integer & Serializable) o) {
            case 1 -> {}
            case 2 -> {}
            default -> {}
        }
    }
}
