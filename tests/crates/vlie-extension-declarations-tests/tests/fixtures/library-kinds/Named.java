// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// A source of tests/fixtures/library-kinds.jar, compiled with
// `javac -parameters --release 17 Named.java`.
package lib.java;

public class Named {
    public Named(String label) {}

    public int sum(int left, int right) {
        return left + right;
    }
}
