use std::{
    collections::HashSet,
    io::{Cursor, Read},
};

use zip::{
    ZipArchive,
    result::{ZipError, ZipResult},
};

/// Far above any real job log. A larger archive would only exhaust memory, since the
/// whole text is held for search.
const MAX_EXTRACTED_LOG_BYTES: u64 = 512 * 1024 * 1024;

/// Joins the per-step files of a GitHub Actions log archive into `job\tstep\tline` rows.
pub fn extract_workflow_log_archive(body: &[u8]) -> ZipResult<String> {
    extract_workflow_log_archive_within(body, MAX_EXTRACTED_LOG_BYTES)
}

fn extract_workflow_log_archive_within(body: &[u8], byte_limit: u64) -> ZipResult<String> {
    let mut archive = ZipArchive::new(Cursor::new(body))?;
    let mut entries = Vec::new();
    for index in 0..archive.len() {
        let file = archive.by_index_raw(index)?;
        let name = file.name()?.into_owned();
        if !file.is_dir() && name.rsplit('/').next() != Some("system.txt") {
            entries.push((name, index));
        }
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
    // A job's top-level file repeats its step files, so it is skipped before it is
    // decompressed.
    let step_jobs: HashSet<String> = entries
        .iter()
        .filter(|(name, _)| name.contains('/'))
        .map(|(name, _)| entry_context(name).0.to_string())
        .collect();
    entries.retain(|(name, _)| name.contains('/') || !step_jobs.contains(entry_context(name).0));
    entries.sort_by(|left, right| {
        let left = entry_context(&left.0);
        let right = entry_context(&right.0);
        (left.0, left.2, left.1).cmp(&(right.0, right.2, right.1))
    });

    let mut remaining = byte_limit;
    let mut output = String::new();
    let mut bytes = Vec::new();
    for (name, index) in entries {
        bytes.clear();
        archive
            .by_index(index)?
            .take(remaining.saturating_add(1))
            .read_to_end(&mut bytes)?;
        remaining =
            remaining
                .checked_sub(bytes.len() as u64)
                .ok_or(ZipError::UnsupportedArchive(
                    "workflow logs are too large to show",
                ))?;
        let (job, step, _) = entry_context(&name);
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

    #[test]
    fn refuses_archives_that_expand_past_the_limit() {
        let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
        archive
            .start_file("test/1_Build.txt", SimpleFileOptions::default())
            .unwrap();
        archive.write_all(&[b'a'; 64]).unwrap();
        let bytes = archive.finish().unwrap().into_inner();

        assert!(extract_workflow_log_archive_within(&bytes, 64).is_ok());
        assert!(matches!(
            extract_workflow_log_archive_within(&bytes, 63),
            Err(ZipError::UnsupportedArchive(_))
        ));
    }
}
