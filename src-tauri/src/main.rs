// يمنع ظهور نافذة الطرفية على ويندوز في وضع الإصدار
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    build_monitor_lib::run()
}
