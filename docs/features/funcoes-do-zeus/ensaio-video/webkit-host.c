// ENSAIO: abre uma URL no WebKitGTK do sistema com os mesmos ajustes do app (enable-media-stream; permissão de
// mídia concedida) e câmera de mentira. Uso: webkit-host <url> <segundos>
#include <webkit2/webkit2.h>
static gboolean permitir(WebKitWebView *v, WebKitPermissionRequest *r, gpointer d) { webkit_permission_request_allow(r); return TRUE; }
static gboolean fim(gpointer d) { gtk_main_quit(); return FALSE; }
int main(int argc, char **argv) {
  gtk_init(&argc, &argv);
  GtkWidget *w = gtk_window_new(GTK_WINDOW_TOPLEVEL);
  gtk_window_set_default_size(GTK_WINDOW(w), 1300, 900);
  WebKitWebView *v = WEBKIT_WEB_VIEW(webkit_web_view_new());
  WebKitSettings *s = webkit_web_view_get_settings(v);
  webkit_settings_set_enable_media_stream(s, TRUE);
  webkit_settings_set_enable_mock_capture_devices(s, TRUE);
  webkit_settings_set_enable_write_console_messages_to_stdout(s, TRUE);
  g_signal_connect(v, "permission-request", G_CALLBACK(permitir), NULL);
  gtk_container_add(GTK_CONTAINER(w), GTK_WIDGET(v));
  webkit_web_view_load_uri(v, argv[1]);
  gtk_widget_show_all(w);
  g_timeout_add_seconds(atoi(argv[2]), fim, NULL);
  gtk_main();
  return 0;
}
