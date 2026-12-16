use super::*;

#[test]
fn formats_local_date_and_time_for_each_language() {
    let time = chrono::NaiveDate::from_ymd_opt(2026, 12, 4)
        .unwrap()
        .and_hms_opt(9, 8, 7)
        .unwrap();
    assert_eq!(
        format_timestamp(&time, Language::French),
        "04/12/2026 09:08:07"
    );
    assert_eq!(
        format_timestamp(&time, Language::English),
        "12/04/2026 09:08:07"
    );
}
