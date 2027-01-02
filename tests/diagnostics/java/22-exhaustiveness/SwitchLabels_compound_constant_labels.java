//! tests: J22003 compound-selector-dominated-constant
//! tests: J22004 compound-selector-duplicate-constant
//! tests: J22012 compound-selector-variable-label
//! tests: J22013 compound-selector-incompatible-constant
//! tests: J22017 compound-selector-non-constant-label
//! verdict: javac 27.0.1.1 reject h=4927693cc4039bcb compiler.err.pattern.dominated@14:18 compiler.err.duplicate.case.label@22:13 compiler.err.const.expr.req@30:18 compiler.err.constant.label.not.compatible@38:18 compiler.err.constant.label.not.compatible@46:18 compiler.err.pattern.or.enum.req@54:18

import java.io.Serializable;

class SwitchLabelsCompoundConstantLabels {
    void dominatedConstantOnBoxedIntersection(Object o) {
        switch ((Integer & Serializable) o) {
            case Integer i -> {}
            case 1 -> {}
            //~^ J22003 compound-selector-dominated-constant
        }
    }

    void duplicateConstantOnBoxedIntersection(Object o) {
        switch ((Integer & Serializable) o) {
            case 1 -> {}
            case 1 -> {}
            //~^ J22004 compound-selector-duplicate-constant
            default -> {}
        }
    }

    void nonConstantOnBoxedIntersection(Object o, int k) {
        switch ((Integer & Serializable) o) {
            case k -> {}
            //~^ J22017 compound-selector-non-constant-label
            default -> {}
        }
    }

    void stringConstantOnStringIntersection(Object o) {
        switch ((String & Serializable) o) {
            case "a" -> {}
            //~^ J22013 compound-selector-incompatible-constant
            default -> {}
        }
    }

    void intConstantOnNumberIntersection(Object o) {
        switch ((Number & Serializable) o) {
            case 1 -> {}
            //~^ J22013 compound-selector-incompatible-constant
            default -> {}
        }
    }

    <T extends Runnable> void variableOnTypeParamSelector(T t, T other) {
        switch (t) {
            case other -> {}
            //~^ J22012 compound-selector-variable-label
            default -> {}
        }
    }
}
