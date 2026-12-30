// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: classpath/lib/p/Version.java =====
package p;

public class Version {
    public String compareTo(Version other) { return ""; }
}

// ===== file: q/Use.kt =====
package q

import p.Version

fun compare(a: Version, b: Version) {
    a < b //~ K18003 java-method
    //~^ K18005 java-signature
}
