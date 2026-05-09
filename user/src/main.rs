#![no_std]
#![no_main]

use core::panic::PanicInfo;
use user::*;

fn execute_command(cmd: &str, shared_win: &mut SharedWindow) {
    let cmd = cmd.trim();
    if cmd.is_empty() { return; }

    let mut parts = cmd.split_whitespace();
    if let Some(cmd_name) = parts.next() {
        match cmd_name {
            "help" => {
                println!("GFOS2 Buildin commands:");
                println!("  help         - Show this message");
                println!("  echo <msg>   - Print a msg");
                println!("  clear        - Clear the screen output");
                println!("  draw         - Test Shared Memory GUI Drawing");
                println!("  benchmark    - Run animation benchmark");
                println!("  exit         - Terminate shell");
            }
            "echo" => {
                if let Some(idx) = cmd.find("echo ") { println!("{}", &cmd[idx + 5..]); } else { println!(); }
            }
            "clear" => { for _ in 0..20 { println!(); } }
            "draw" => {
                if shared_win.ready() {
                    println!("Drawing GUI box via shared memory!");
                    shared_win.draw_rect(50, 50, 50, 50, 0xFF00FF);
                    shared_win.invalidate();
                } else {
                    println!("Error: Failed to map Window 0.");
                }
            }
            "benchmark" => {
                if shared_win.ready() {
                    println!("Running animation 100 times...");
                    let start = sys_uptime();
                    for i in 0..100 {
                        shared_win.draw_rect(500, 50 + (i % 20) as usize, 40, 40, (i as u32 * 0x123456) & 0xFFFFFF);
                        shared_win.invalidate();
                    }
                    let end = sys_uptime();
                    println!("Benchmark complete in {} ticks!", end - start);
                } else {
                    println!("Error: Failed to map Window 0.");
                }
            }
            "exit" => {
                println!("Exiting shell...");
                sys_exit();
            }
            _ => { println!("bash: {}: command not found", cmd_name); }
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    let mut shared_win = SharedWindow::new(0, 600, 400);

    let mut line_buf = [0u8; 256];
    let mut line_len = 0;

    let mut draw_color: u32 = 0x00FF00;
    let mut events = EventQueue::new();

    let mut mouse_x: i32 = 300;
    let mut mouse_y: i32 = 200;

    // Clear screen first
    if shared_win.ready() {
        shared_win.draw_rect(0, 0, 600, 400, 0x111111);
        shared_win.invalidate();
    }

    println!("GFOS2 basic shell ready!");
    print!("root@gfos2:~# ");

    loop {
        if let Some(event) = events.poll() {
            match event {
                Event::Mouse { dx, dy, buttons } => {
                    if shared_win.ready() {
                        mouse_x = (mouse_x + dx).clamp(0, 580);
                        mouse_y = (mouse_y + dy).clamp(0, 380);

                        if buttons > 0 {
                            draw_color = draw_color.wrapping_add(0x000509);
                        }
                    }
                }
                Event::Key(c) => {
                    if c == '\n' {
                        println!();
                        if let Ok(line_str) = core::str::from_utf8(&line_buf[..line_len]) {
                            execute_command(line_str, &mut shared_win);
                        }
                        line_len = 0;
                        print!("root@gfos2:~# ");
                    } else if c == '\x08' || c == '\x7F' {
                        if line_len > 0 {
                            line_len -= 1;
                            print!("\x08 \x08");
                        }
                    } else if line_len < line_buf.len() {
                        line_buf[line_len] = c as u8;
                        line_len += 1;
                        print!("{}", c);
                    }
                }
                Event::Unknown => {}
            }
        }
    }
}

#[panic_handler]
fn panic(info: &PanicInfo) -> ! {
    println!("USER PANIC: {}", info);
    sys_exit();
}



