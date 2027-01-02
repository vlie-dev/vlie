//! expect: none
//! tests: J22006 compound-selector-non-erasure-bound-clean
//! tests: J22007 compound-selector-non-erasure-bound-clean
//! verdict: javac 27.0.1.1 accept h=f519d8a3fc05dd9f

import java.io.Serializable;

class SwitchLabelsCompoundSelectorsNegative {
    void secondBoundWithDefault(Object o) {
        switch ((Runnable & Serializable) o) {
            case Serializable s -> {}
            default -> {}
        }
    }

    <T extends Runnable & Serializable> void typeParamSecondBoundWithDefault(T t) {
        switch (t) {
            case Serializable s -> {}
            default -> {}
        }
    }

    <T extends Runnable> void guardedUnconditionalWithDefault(T t) {
        switch (t) {
            case Runnable r when r != null -> {}
            default -> {}
        }
    }
}
