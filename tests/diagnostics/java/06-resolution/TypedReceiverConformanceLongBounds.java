//! verdict: javac 27.0.1.1 accept h=7e9e2fd67f3cb614
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class LongReceiverBounds {
    <A extends B, B extends C, C extends D, D extends E, E extends F,
     F extends G, G extends H, H extends I, I extends J,
     J extends CharSequence> int length(A value) {
        return value.length();
    }
}
