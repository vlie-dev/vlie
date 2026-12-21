//! expect: none
//! verdict: javac 25.0.5 accept h=5a2e58f8fbee84c8
package test;

import java.util.List;

class WildcardCapture {
    void readOnly(List<? extends Number> nums) {
    }

    void writeOnly(List<? super Integer> nums) {
    }

    void unbounded(List<?> items) {
    }
}
