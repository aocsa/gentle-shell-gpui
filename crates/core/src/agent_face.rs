//! Which of the five faces stands for an agent session in the left navigator.

use std::path::Path;

/// One of the five faces (`crates/app/assets/paper-light`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentFace {
    Blue,
    Orange,
    Teal,
    Coral,
    Green,
}

impl AgentFace {
    pub const ALL: [Self; 5] = [
        Self::Blue,
        Self::Orange,
        Self::Teal,
        Self::Coral,
        Self::Green,
    ];

    /// The face of pane `pane` (its place among the tab's panes) of a tab
    /// opened at stamp `opened` ([`crate::workspaces::TabStamps`]): stable
    /// across renames, reorders and restarts. A tab saved before stamps
    /// (`opened` 0) goes by the name of its `session` file instead.
    pub fn for_tab(opened: u64, session: Option<&Path>, pane: usize) -> Self {
        let seed = match opened {
            0 => session
                .and_then(Path::file_name)
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            opened => opened.to_string(),
        };
        // The same hashing as a workspace badge's color from its name.
        let hash = seed
            .bytes()
            .fold(5381u32, |h, b| h.wrapping_mul(33) ^ u32::from(b));
        Self::ALL[(hash as usize % Self::ALL.len() + pane) % Self::ALL.len()]
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::AgentFace;

    /// Tabs opened one after another reach every face, and one tab keeps its
    /// own.
    #[test]
    fn every_face_is_reachable_and_a_seed_keeps_its_face() {
        let faces: Vec<_> = (1_700_000_000_000..1_700_000_000_050u64)
            .map(|opened| AgentFace::for_tab(opened, None, 0))
            .collect();
        for face in AgentFace::ALL {
            assert!(faces.contains(&face), "{face:?}: {faces:?}");
        }
        for (i, face) in faces.iter().enumerate() {
            let opened = 1_700_000_000_000 + i as u64;
            assert_eq!(AgentFace::for_tab(opened, None, 0), *face);
        }
    }

    /// The panes of a split tab are told apart.
    #[test]
    fn the_panes_of_one_tab_have_their_own_faces() {
        let mut faces: Vec<_> = (0..5)
            .map(|pane| AgentFace::for_tab(1_700_000_000_000, None, pane))
            .collect();
        faces.dedup();
        assert_eq!(faces.len(), 5);
    }

    /// A stamped tab ignores its session (a new conversation keeps the face);
    /// a tab saved before stamps goes by its session file's name, wherever
    /// the folder is.
    #[test]
    fn the_session_file_name_only_stands_in_for_a_missing_stamp() {
        let session = |i: usize| format!("/a/sessions/{i}.jsonl");
        for i in 0..20 {
            let file = session(i);
            assert_eq!(
                AgentFace::for_tab(7, Some(Path::new(&file)), 0),
                AgentFace::for_tab(7, None, 0),
            );
            assert_eq!(
                AgentFace::for_tab(0, Some(Path::new(&file)), 0),
                AgentFace::for_tab(0, Some(Path::new(&format!("/b/{i}.jsonl"))), 0),
            );
        }
        let faces: Vec<_> = (0..40)
            .map(|i| AgentFace::for_tab(0, Some(Path::new(&session(i))), 0))
            .collect();
        for face in AgentFace::ALL {
            assert!(faces.contains(&face), "{face:?}: {faces:?}");
        }
    }
}
