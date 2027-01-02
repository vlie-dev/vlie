// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
package fixture;

public enum JavaChoice {
    A, B(1);
    JavaChoice() {}
    JavaChoice(int count) {}
}
