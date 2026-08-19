use std::{collections::HashMap, time::{Duration, Instant}};
use tokio::sync::RwLock;
use std::sync::Arc;
use tokio::net::UdpSocket;

struct CacheRecord {
    _key: String,
    value: [u8; 4],
    expires_at: Instant
}

struct AetherDNS {
    cache: RwLock<HashMap<String, CacheRecord>>
}

impl CacheRecord {
    fn new(key: &String, value: [u8; 4], expiry: Instant) -> Self {
        Self { _key: key.to_string(), value: value, expires_at: expiry }
    }
    
    fn is_expired(&self) -> bool {
        let now = Instant::now();
        if now >= self.expires_at {
            return true;
        } else {
            return false;
        }
    }
}

impl AetherDNS {
    fn new() -> Self {
        Self { cache: RwLock::new(HashMap::new())}
    }

    async fn insert(&self, key: String, value: [u8; 4], ttl_seconds: u64) {
        let expiry = Instant::now() + Duration::from_secs(ttl_seconds);
        let record = CacheRecord::new(&key, value, expiry);
        let mut lock = self.cache.write().await;
        lock.insert(key, record);
    }
    
    async fn get(&self, key: &str) -> Option<[u8; 4]> {
        let lock = self.cache.read().await;
        if let Some(record) = lock.get(key) {
            if record.is_expired() {
                drop(lock);

                let mut write_lock = self.cache.write().await;
                write_lock.remove(key);
                return None;
            } else {
                return Some(record.value);
            }
        } else {
            return None;
        }
    }
}

#[tokio::main]
async fn main() {
    println!("=== AETHER DNS CACHE MANAGER CORE ===");
    let db = Arc::new(AetherDNS::new());
    
    // Bind to your system's official local DNS listening port
    let socket = UdpSocket::bind("127.0.0.1:53").await.unwrap();
    println!("Successfully listening on loopback port 53...");

    loop {
        let mut alloc_buf = [0u8; 512];
        if let Ok((bytes_received, source_addr)) = socket.recv_from(&mut alloc_buf).await {
            let mut website_name = String::new();
            let mut index = 12; // DNS Questions always start exactly at byte offset 12

            // 🛡️ The Defensive Parsing Machine Loops
            while index < bytes_received {
                let length = match alloc_buf.get(index) {
                    Some(&len) => len as usize,
                    None => break,
                };

                if length == 0 {
                    break; 
                }
                index += 1;

                if index + length <= bytes_received {
                    if let Some(raw_bytes) = alloc_buf.get(index..index + length) {
                        if let Ok(part) = std::str::from_utf8(raw_bytes) {
                            if !website_name.is_empty() {
                                website_name.push('.');
                            }
                            website_name.push_str(part);
                        }
                    }
                } else {
                    break; 
                }

                index += length;
            }

            if website_name.is_empty() {
                continue; 
            }

            // --- THE CACHE DECISION HUB ---
            if let Some(cached_ip) = db.get(&website_name).await {
                println!("[⚡ CACHE HIT] {:?}", cached_ip);
            } else {
                println!("[🔍 CACHE MISS]");
                let temp_socket = UdpSocket::bind("0.0.0.0:0").await.unwrap();
                temp_socket.send_to(&alloc_buf[..bytes_received], "8.8.8.8:53").await.unwrap();

                let mut receive_buffer = [0u8; 512];
                let (response_bytes, _) = temp_socket.recv_from(&mut receive_buffer).await.unwrap();

                // Skip past the original Question Type and Class flags to reach the Answer section
                let answer_index = index + 4;

                // 🛡️ Defensive Check: Ensure the buffer has enough bytes to read the Answer metadata
                if answer_index + 16 <= response_bytes {
                    // Skip Answer Name Pointer (2B), Type (2B), and Class (2B) = 6 bytes total
                    let ttl_start = answer_index + 6;
                    
                    if let Some(ttl_bytes) = receive_buffer.get(ttl_start..ttl_start + 4) {
                        let raw_ttl = u32::from_be_bytes(ttl_bytes.try_into().unwrap());
                        
                        // Safety Valve: Catch shifted or absurdly massive TTLs
                        let dynamic_ttl = if raw_ttl > 86400 { 300 } else if raw_ttl == 0 { 60 } else { raw_ttl as u64 };

                        // Move past TTL (4B) and Data Length (2B) = 6 bytes total
                        let ip_start = ttl_start + 4 + 2;

                        if let Some(ip_bytes) = receive_buffer.get(ip_start..ip_start + 4) {
                            let mut dynamic_ip = [0u8; 4];
                            dynamic_ip.copy_from_slice(ip_bytes);

                            // Seed the authentic, beautifully aligned byte array data!
                            db.insert(website_name.clone(), dynamic_ip, dynamic_ttl).await;
                            println!(
                                "[✅ CACHE SEEDED] Saved {} -> {:?} | Real Wire TTL: {}s", 
                                website_name, dynamic_ip, dynamic_ttl
                            );
                        }
                    }
                }
                // Relay the exact response payload straight back to the host machine loop
                socket.send_to(&receive_buffer[..response_bytes], source_addr).await.unwrap();
            }
        }
    }
}
