//! tests: J20001 for-update-lambda-body
//! verdict: javac 27.0.1.1 reject h=965e061407740010 compiler.err.unreachable.stmt@11:17
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class UnreachableStatementForUpdateLambda {
    void run(Runnable r) {}

    void f() {
        for (int i = 0; ; run(() -> {
            return;
            int x = 1; //~ J20001
        })) {
            break;
        }
    }
}
