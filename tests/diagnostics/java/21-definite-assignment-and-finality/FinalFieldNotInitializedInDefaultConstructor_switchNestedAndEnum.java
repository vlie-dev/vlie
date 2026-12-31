//! tests: J21004 switch-local-class
//! tests: J21004 nested-local-class
//! tests: J21004 nested-anonymous-class
//! tests: J21004 enum-constant-body
//! verdict: javac 27.0.1.1 reject h=62cabb64fbe978be compiler.err.var.not.initialized.in.default.constructor@13:31 compiler.err.var.not.initialized.in.default.constructor@19:27 compiler.err.var.not.initialized.in.default.constructor@24:27 compiler.err.var.not.initialized.in.default.constructor@31:23
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class LocalClassInits {
    void f(int k) {
        switch (k) {
            case 1:
                class InSwitch {
                    final int a; //~ J21004 switch-local-class
                }
                break;
        }
        class Local {
            class NestedInLocal {
                final int b; //~ J21004 nested-local-class
            }
        }
        Object anon = new Object() {
            class NestedInAnon {
                final int c; //~ J21004 nested-anonymous-class
            }
        };
    }

    enum E {
        ONE {
            final int d; //~ J21004 enum-constant-body
        };
    }
}
