//! expect: none
//! verdict: javac 27.0.1.1 accept h=5a2e58f8fbee84c8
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
