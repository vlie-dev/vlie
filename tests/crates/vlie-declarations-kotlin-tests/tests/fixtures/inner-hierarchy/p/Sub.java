// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package p;
public class Sub extends Outer<TagA>.Parent<TagB> {
    public Sub(Outer<TagA> o) {
        o.super();
    }
}
