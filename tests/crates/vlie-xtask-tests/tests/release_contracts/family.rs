// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_xtask_release::pgo::family::*;


    const fn process(id: u32, parent: u32, group: u32, started: i64) -> Process {
        Process {
            id,
            parent,
            group,
            started,
        }
    }

    fn family(id: u32, started: i64) -> Family {
        Family::from_process(process(id, 0, 0, started))
    }

    fn ids(family: &Family) -> Vec<u32> {
        family.members().iter().map(|member| member.id).collect()
    }

    #[test]
    fn a_member_stays_known_after_its_parent_ended() {
        let mut family = family(10, 100);
        family.observe(&[
            process(12, 11, 12, 103),
            process(11, 10, 5, 101),
            process(10, 5, 5, 100),
            // One of the user, and the caller with its other children.
            process(40, 1, 40, 102),
            process(5, 1, 5, 50),
            process(6, 5, 5, 101),
        ]);
        assert_eq!(ids(&family), [10, 11, 12]);
        // The daemon has another parent now. It starts a worker, and a process
        // of its group whose own parent is gone.
        family.observe(&[
            process(12, 1, 12, 104),
            process(13, 12, 12, 110),
            process(14, 1, 12, 111),
        ]);
        assert_eq!(ids(&family), [10, 11, 12, 13, 14]);
    }

    #[test]
    fn a_reused_id_makes_no_relative() {
        // Windows names a parent that ended before the member got its id.
        let mut windows = family(10, 100);
        windows.observe(&[process(20, 10, 0, 40), process(10, 5, 0, 100)]);
        assert_eq!(ids(&windows), [10]);
        // The command ended, and another process has its id and children.
        let mut later = family(10, 100);
        later.observe(&[process(10, 1, 10, 500), process(21, 10, 10, 501)]);
        assert_eq!(ids(&later), [10]);
    }

    #[test]
    fn the_lists_of_both_systems_are_read() {
        let unix = "    1     0     1 Ss   Thu Jan  1 00:00:05 2026\n\
                    \x20  77     1    77 Z    Thu Dec 31 15:29:28 2026\n\
                    \x20 275     1    77 Sl+  Thu Dec 31 15:29:28 2026\n";
        assert_eq!(
            parse(unix).unwrap(),
            [
                process(1, 0, 1, 1_767_225_605),
                process(275, 1, 77, 1_798_730_968)
            ]
        );
        assert_eq!(
            parse("4 0 0 R 1798730968\r\n\r\n").unwrap(),
            [process(4, 0, 0, 1_798_730_968)]
        );
        assert!(parse("ps: illegal option").is_err());
    }

    #[test]
    fn this_process_is_in_the_list() {
        let own = std::process::id();
        assert!(list().unwrap().iter().any(|process| process.id == own));
    }
}
