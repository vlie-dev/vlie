//! tests: J22003 compound-selector-dominated-pattern
//! tests: J22006 compound-selector-duplicate-unconditional
//! tests: J22007 compound-selector-unconditional-and-default
//! verdict: javac 27.0.1.1 reject h=268cca54841f3c33 compiler.err.unconditional.pattern.and.default@13:13 compiler.err.unconditional.pattern.and.default@21:13 compiler.err.unconditional.pattern.and.default@29:13 compiler.err.unconditional.pattern.and.default@37:13 compiler.err.duplicate.unconditional.pattern@45:18 compiler.err.duplicate.unconditional.pattern@53:18 compiler.err.pattern.dominated@61:18

import java.io.Serializable;
import java.util.List;

class SwitchLabelsCompoundSelectors {
    <T extends Runnable> void uncondDefaultTypeParam(T t) {
        switch (t) {
            case Runnable r -> {}
            default -> {}
            //~^ J22007 compound-selector-unconditional-and-default
        }
    }

    void uncondDefaultIntersection(Object o) {
        switch ((Runnable & Serializable) o) {
            case Runnable r -> {}
            default -> {}
            //~^ J22007 compound-selector-unconditional-and-default
        }
    }

    void uncondDefaultCaptured(List<? extends Runnable> xs) {
        switch (xs.get(0)) {
            case Runnable r -> {}
            default -> {}
            //~^ J22007 compound-selector-unconditional-and-default
        }
    }

    <T extends Integer> void uncondDefaultBoxedTypeParam(T t) {
        switch (t) {
            case Integer i -> {}
            default -> {}
            //~^ J22007 compound-selector-unconditional-and-default
        }
    }

    <T extends Runnable> void dupUncondTypeParam(T t) {
        switch (t) {
            case Runnable r -> {}
            case Object o -> {}
            //~^ J22006 compound-selector-duplicate-unconditional
        }
    }

    void dupUncondIntersection(Object o) {
        switch ((Runnable & Serializable) o) {
            case Object x -> {}
            case Runnable r -> {}
            //~^ J22006 compound-selector-duplicate-unconditional
        }
    }

    void dominatedSecondIntersectionBound(Object o) {
        switch ((Runnable & Serializable) o) {
            case Object x -> {}
            case Serializable s -> {}
            //~^ J22003 compound-selector-dominated-pattern
        }
    }
}
