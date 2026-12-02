// src/ui/websocket.rs

use std::sync::Arc;
use tokio::sync::{
    Mutex,
    MutexGuard,
    broadcast,
    broadcast::error::RecvError,
};
use tokio::net::{
    TcpListener,
    TcpStream,
};
use tokio_tungstenite::{
    accept_async,
    WebSocketStream,
    tungstenite::{Message, Error},
};
use futures_util::{
    StreamExt,
    SinkExt,
    stream::SplitSink,
};

use crate::core::board::{Board, BoardMessage, BoardEvent};

pub async fn run_websocket_ui(addr: &str, board: Arc<Mutex<Board>>) {
    let listener: TcpListener = TcpListener::bind(addr).await.expect("Impossible to bind port WS");
    
    println!("[WS-UI] UI WebSocket server running on ws://{}", addr);

    while let Ok((stream, _)) = listener.accept().await {
        let board_clone: Arc<Mutex<Board>> = board.clone();
        tokio::spawn(async move {
            if let Err(e) = handle_connection(stream, board_clone).await {
                eprintln!("[WS-UI] connexion error : {:?}", e);
            }
        });
    }
}

async fn handle_connection(
    stream: tokio::net::TcpStream, 
    board : Arc<Mutex<Board>>
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let ws: WebSocketStream<TcpStream> = accept_async(stream).await?;
    let (ws_tx_raw, mut ws_rx) = ws.split();

    // clone sink for each task
    let ws_tx: Arc<Mutex<SplitSink<WebSocketStream<TcpStream>, Message>>> = Arc::new(Mutex::new(ws_tx_raw));

    // Task 1: Board -> UI (Broadcast)
    {
        let board: Arc<Mutex<Board>> = board.clone();
        let ws_tx: Arc<Mutex<SplitSink<WebSocketStream<TcpStream>, Message>>> = ws_tx.clone();

        tokio::spawn(async move {
            let mut rx: broadcast::Receiver<BoardEvent> = {
                let board_guard: MutexGuard<'_, Board> = board.lock().await;
                board_guard.tx.subscribe()
            };
        
            /*
            while let Ok(event) = rx.recv().await {
                if let Ok(json) = serde_json::to_string(&event) {
                    let _ = ws_tx.lock().await.send(Message::Text(json)).await;
                }
            }
            */

            loop {
                let event: BoardEvent = match rx.recv().await {
                    Ok(event) => event,

                    Err(RecvError::Lagged(skipped)) => {
                        eprintln!("[WS-UI] WARNING: skipped {} board events", skipped);
                        // allow usage of channel while skipped messages
                        continue;
                    }

                    Err(RecvError::Closed) => {
                        println!("[WS-UI] board broadcast channel closed");
                        break;
                    }
                };

                let json: String = match serde_json::to_string(&event) {
                    Ok(json) => json,

                    Err(error) => {
                        eprintln!("[WS-UI] failed to serialize BoardEvent: {}", error);
                        continue;
                    }
                };

                let send_result: Result<(), Error> = ws_tx.lock().await.send(Message::Text(
                    json
                )).await;

                if let Err(error) = send_result {
                    eprintln!("[WS-UI] websocket send failed: {}", error);
                    break;
                }
            }
        });
    }

    // Task 2: UI -> Board
    while let Some(Ok(Message::Text(text))) = ws_rx.next().await {

        // try to parse a generic message with field "type"
        if let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) {

            // if get_history
            if json.get("type") == Some(&serde_json::Value::String("get_history".into())) {

                println!("[WS-UI] retrieving board history");

                let (messages, mission_graph) = {
                    let board_guard: MutexGuard<'_, Board> = board.lock().await;

                    (
                        board_guard.messages.clone(),
                        board_guard.mission.graph.clone(),
                    )
                };

                // send history to client
                let payload: serde_json::Value = serde_json::json!({
                    "type"   : "history",
                    "payload": messages
                });
                
                println!("[WS-UI] sending board history to UI");
                
                let _ = ws_tx.lock().await.send(Message::Text(
                    payload.to_string()
                )).await;

                // send initial state of mission graph
                let mission_payload: serde_json::Value = serde_json::json!({
                    "type"   : "mission_state",
                    "payload": mission_graph
                });

                println!("[WS-UI] sending graph to UI");

                let _ = ws_tx.lock().await.send(Message::Text(
                    mission_payload.to_string()
                )).await;

                continue;
            }
        }

        // otherwise, try to parse normal BoardMessage
        if let Ok(msg) = serde_json::from_str::<BoardMessage>(&text) {

            println!("[WS-UI] publish message to board");
            
            {
                let mut board_guard: MutexGuard<'_, Board> = board.lock().await;
                board_guard.publish(msg);
            }
        }
    }

    Ok(())
}