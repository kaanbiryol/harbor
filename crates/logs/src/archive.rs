use std::{
    collections::HashSet,
    io::{Cursor, Read},
};

use zip::{ZipArchive, result::ZipResult};

/// Joins the per-step files of a GitHub Actions log archive into `job\tstep\tline` rows.
pub fn extract_workflow_log_archive(body: &[u8]) -> ZipResult<String> {
    let reader = Cursor::new(body);
    let mut archive = ZipArchive::new(reader)?;
    let mut entries = Vec::new();

    for index in 0..archive.len() {
        let mut file = archive.by_index(index)?;
        let name = file.name()?.into_owned();
        if file.is_dir() || name.rsplit('/').next() == Some("system.txt") {
            continue;
        }

        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        entries.push((name, bytes));
    }

    fn entry_context(name: &str) -> (&str, &str, u32) {
        fn numbered_name(name: &str) -> (u32, &str) {
            let name = name.trim_end_matches(".txt");
            name.split_once('_')
                .and_then(|(number, name)| number.parse().ok().map(|number| (number, name)))
                .unwrap_or((0, name))
        }
        match name.rsplit_once('/') {
            Some((job, step)) => {
                let (number, step) = numbered_name(step);
                (job, step, number)
            }
            None => (numbered_name(name).1, "Output", 0),
        }
    }
    entries.sort_by(|left, right| {
        let left = entry_context(&left.0);
        let right = entry_context(&right.0);
        (left.0, left.2, left.1).cmp(&(right.0, right.2, right.1))
    });
    let step_jobs: HashSet<String> = entries
        .iter()
        .filter(|(name, _)| name.contains('/') && !name.ends_with("/system.txt"))
        .map(|(name, _)| entry_context(name).0.to_string())
        .collect();
    let output_capacity = entries.iter().map(|(_, bytes)| bytes.len() + 1).sum();
    let mut output = String::with_capacity(output_capacity);
    for (name, bytes) in entries {
        let (job, step, _) = entry_context(&name);
        if !name.contains('/') && step_jobs.contains(job) {
            continue;
        }
        for line in String::from_utf8_lossy(&bytes)
            .trim_start_matches('\u{feff}')
            .lines()
        {
            output.push_str(job);
            output.push('\t');
            output.push_str(step);
            output.push('\t');
            output.push_str(line);
            output.push('\n');
        }
    }

    Ok(output)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::*;

    #[test]
    fn extracts_workflow_log_archive_in_name_order() {
        let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
        archive
            .start_file("2_test.txt", SimpleFileOptions::default())
            .unwrap();
        archive.write_all(b"test\n").unwrap();
        archive
            .start_file("1_build.txt", SimpleFileOptions::default())
            .unwrap();
        archive.write_all(b"build").unwrap();
        let bytes = archive.finish().unwrap().into_inner();

        let text = extract_workflow_log_archive(&bytes).unwrap();

        assert_eq!(text, "build\tOutput\tbuild\ntest\tOutput\ttest\n");
    }

    #[test]
    fn preserves_step_context_and_numeric_order_without_duplicate_job_logs() {
        let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in [
            ("0_test.txt", "duplicate"),
            ("test/10_Cleanup.txt", "cleanup"),
            ("test/2_Build.txt", "build"),
            ("1_other.txt", "other"),
        ] {
            archive
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            archive.write_all(text.as_bytes()).unwrap();
        }
        let bytes = archive.finish().unwrap().into_inner();
        assert_eq!(
            extract_workflow_log_archive(&bytes).unwrap(),
            "other\tOutput\tother\ntest\tBuild\tbuild\ntest\tCleanup\tcleanup\n"
        );
    }

    #[test]
    fn system_logs_do_not_replace_the_main_job_output() {
        let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in [
            ("2_profile _ branch.txt", "\u{feff}build\ntests"),
            ("profile _ branch/system.txt", "runner ready"),
        ] {
            archive
                .start_file(name, SimpleFileOptions::default())
                .unwrap();
            archive.write_all(text.as_bytes()).unwrap();
        }
        let bytes = archive.finish().unwrap().into_inner();
        let text = extract_workflow_log_archive(&bytes).unwrap();
        assert!(text.contains("profile _ branch\tOutput\tbuild\n"));
        assert!(text.contains("profile _ branch\tOutput\ttests\n"));
        assert!(!text.contains("runner ready"));
        assert_eq!(text.lines().count(), 2);
    }
}
