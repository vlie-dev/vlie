//! expect: none
//! verdict: javac 27.0.1.1 accept h=8db34a91652cd88f
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class SiblingMethodsResolveNestedType {
    static class Value {
        int number() { return 1; }
    }

    Value make() { return new Value(); }
    int first() { return make().number(); }
    int second() { return new Value().number(); }
}
